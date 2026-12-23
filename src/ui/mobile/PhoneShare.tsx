import { useState } from "react";
import { asksFor, sizeOf, usable, whereOf, type SharedFile } from "../../domain/mobile/share";
import { chatAgent } from "../../application/agents/agents";
import { titleOf, usePhoneStore } from "../../application/mobile/phone";
import { cancelShare, sendShare, useShareStore } from "../../application/mobile/share";
import { nameOf } from "../../shared/plugins";
import { Icon } from "../components/Icon";
import { useDerived } from "../hooks/useDerived";
import { useT } from "../hooks/useT";
import { Label, PickPill } from "./PhoneParts";

/** What another app shared to Relay (design: Shared to Relay): a preview of it, asks as chips that fill the message,
 *  where it goes (a new conversation, or one of the list), your own words, Send. Cancel steps back to the app that shared. */
export function Share() {
  const { t } = useT();
  const share = useShareStore(s => s.share);
  const busy = useShareStore(s => s.busy);
  const error = useShareStore(s => s.error);
  const list = usePhoneStore(s => s.list);
  const rows = useDerived(() =>
    usePhoneStore.getState().list.map(c => ({ key: c.key, title: titleOf(c.key), mac: c.shared })),
  );
  const [own, setOwn] = useState("");
  // a direct share target (the share sheet's first row) presets it
  const [where, setWhere] = useState<string | null>(() =>
    share
      ? whereOf(
          share,
          usePhoneStore.getState().list.map(c => c.key),
        )
      : null,
  );
  const agent = useDerived(() => nameOf(chatAgent(where ?? "")));
  if (!share) return null;
  const withFiles = usable(share).length > 0;
  const ask = (id: string) => {
    const text = t(`phone.share.ask.${id}` as never);
    setOwn(own === text ? "" : text);
  };
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="flex flex-none items-center justify-between px-2 pb-2">
        <button className="flex h-11 min-w-16 items-center px-3 text-base text-accent-text" onClick={cancelShare}>
          {t("phone.cancel")}
        </button>
        <h1 className="text-lg font-semibold">{t("phone.share.title")}</h1>
        <span className="min-w-16" />
      </header>
      <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto px-4 pt-1 pb-4">
        <section className="flex flex-col gap-2.5 rounded-2xl bg-well p-3.5">
          {share.subject ? <span className="font-semibold wrap-anywhere">{share.subject}</span> : null}
          {share.text ? (
            <p className="line-clamp-6 text-sm leading-snug wrap-anywhere whitespace-pre-line">{share.text}</p>
          ) : null}
          {share.files.length ? (
            <ul className="flex flex-wrap gap-2">
              {share.files.map((file, i) => (
                <FileChip key={i} file={file} />
              ))}
            </ul>
          ) : null}
        </section>
        <section className="flex flex-col gap-2">
          <Label>{t("phone.share.asks", { agent })}</Label>
          <div className="flex flex-wrap gap-2">
            {asksFor(share).map(id => {
              const text = t(`phone.share.ask.${id}` as never);
              return (
                <button
                  key={id}
                  aria-pressed={own === text}
                  className={`h-11 rounded-full border px-4 text-sm font-medium ${own === text ? "border-accent bg-accent-soft text-accent-text" : "border-separator-strong"}`}
                  onClick={() => ask(id)}
                >
                  {text}
                </button>
              );
            })}
          </div>
        </section>
        <section className="flex flex-col gap-2">
          <Label>{t("phone.share.where")}</Label>
          <div
            role="radiogroup"
            aria-label={t("phone.share.where")}
            className="flex max-h-60 flex-col overflow-y-auto rounded-2xl bg-well"
          >
            <Choice checked={where === null} onClick={() => setWhere(null)} title={t("phone.share.newConversation")} />
            {rows.map(row => (
              <Choice
                key={row.key}
                checked={where === row.key}
                disabled={row.mac && withFiles}
                onClick={() => setWhere(row.key)}
                title={row.title}
                note={row.mac ? (withFiles ? t("phone.share.macNoFiles") : t("phone.onMac")) : ""}
              />
            ))}
            {!list.length ? <p className="px-3.5 py-3 text-sm text-secondary">{t("phone.share.none")}</p> : null}
          </div>
          {where === null ? (
            <div className="flex flex-wrap gap-2">
              <PickPill kind="model" chat="" />
              <PickPill kind="effort" chat="" />
            </div>
          ) : null}
        </section>
        <textarea
          rows={3}
          className="resize-none rounded-2xl border border-separator-strong bg-bg px-3.5 py-3 text-base leading-snug outline-none placeholder:text-tertiary focus:border-accent"
          placeholder={t("phone.share.ownWords")}
          aria-label={t("phone.share.ownWords")}
          value={own}
          onChange={e => setOwn(e.target.value)}
        />
        {error ? <p className="phone-error">{error}</p> : null}
      </div>
      <div className="flex-none px-4 pt-2 pb-[max(env(safe-area-inset-bottom),1rem)]">
        <button
          className="inline-flex h-13 w-full items-center justify-center gap-2 rounded-2xl bg-accent text-lg font-semibold text-on-accent disabled:opacity-40"
          disabled={busy || !(own.trim() || share.subject || share.text || withFiles)}
          onClick={() => void sendShare(own, where)}
        >
          {busy ? <span className="spinner" /> : null}
          {t("phone.send")}
        </button>
      </div>
    </div>
  );
}

// a type as the chip says it: PDF, PNG, or the part of the mime after the slash
const typeOf = (file: SharedFile) =>
  (/\.([A-Za-z0-9]{1,5})$/.exec(file.name)?.[1] ?? file.mime.split("/")[1] ?? "").toUpperCase();

function FileChip({ file }: { file: SharedFile }) {
  const { t } = useT();
  const detail = file.error
    ? t(file.error === "tooBig" ? "phone.share.tooBig" : "phone.share.unreadable")
    : `${typeOf(file)} · ${sizeOf(file.size)}`;
  return (
    <li className={`flex max-w-full items-center gap-2 rounded-xl bg-bg px-2.5 py-2 ${file.error ? "text-bad" : ""}`}>
      <Icon name={file.error ? "alert" : "file"} className="glyph size-4.5 flex-none" />
      <span className="flex min-w-0 flex-col leading-tight">
        <span className="truncate text-sm font-medium">{file.name}</span>
        <span className={`text-xs ${file.error ? "" : "text-secondary"}`}>{detail}</span>
      </span>
    </li>
  );
}

function Choice({
  checked,
  disabled = false,
  onClick,
  title,
  note = "",
}: {
  checked: boolean;
  disabled?: boolean;
  onClick: () => void;
  title: string;
  note?: string;
}) {
  return (
    <button
      role="radio"
      aria-checked={checked}
      aria-disabled={disabled}
      className={`flex min-h-11 items-center gap-3 border-b border-separator px-3.5 py-2 text-left last:border-b-0 ${disabled ? "opacity-50" : ""}`}
      onClick={() => !disabled && onClick()}
    >
      <span
        className={`grid size-5 flex-none place-items-center rounded-full border-2 ${checked ? "border-accent" : "border-separator-strong"}`}
      >
        {checked ? <span className="size-2.5 rounded-full bg-accent" /> : null}
      </span>
      <span className="flex min-w-0 flex-col leading-tight">
        <span className="truncate">{title}</span>
        {note ? <span className="text-xs text-secondary">{note}</span> : null}
      </span>
    </button>
  );
}

import { useState } from "react";
import { refresh, startConversation, usePhoneStore } from "../../application/mobile/phone";
import { useT } from "../hooks/useT";
import { Label, PickPill, Sheet } from "./PhoneParts";

/** Start a conversation: where it runs (the server; the Mac is for later), what to do, its model and effort. */
export function NewSheet({ onClose }: { onClose: () => void }) {
  const { t } = useT();
  const [text, setText] = useState("");
  const start = () => {
    if (!text.trim()) return;
    onClose();
    startConversation(text.trim());
  };
  return (
    <Sheet onClose={onClose}>
      <div className="flex items-center justify-between">
        <button className="flex h-11 min-w-16 items-center text-base text-accent-text" onClick={onClose}>
          {t("phone.cancel")}
        </button>
        <h2 className="text-lg font-semibold">{t("phone.new")}</h2>
        <span className="min-w-16" />
      </div>
      <div className="flex flex-col gap-2">
        <Label>{t("phone.runsOn")}</Label>
        <div role="radiogroup" aria-label={t("phone.runsOn")} className="grid grid-cols-2 gap-1 rounded-xl bg-well p-1">
          <button
            role="radio"
            aria-checked="true"
            className="h-10 rounded-lg bg-raised text-sm font-semibold shadow-sm"
          >
            {t("phone.server")}
          </button>
          <button
            role="radio"
            aria-checked="false"
            aria-disabled="true"
            className="flex h-10 flex-col items-center justify-center rounded-lg text-sm leading-tight text-tertiary"
            onClick={e => e.preventDefault()}
          >
            {t("phone.myMac")}
            <span className="text-xs">{t("phone.comingLater")}</span>
          </button>
        </div>
      </div>
      <label className="flex flex-col gap-2">
        <Label>{t("phone.whatShould")}</Label>
        <textarea
          autoFocus
          rows={4}
          className="resize-none rounded-2xl border border-separator-strong bg-bg px-3.5 py-3 text-base leading-snug outline-none placeholder:text-tertiary focus:border-accent"
          placeholder={t("phone.promptExample")}
          value={text}
          onChange={e => setText(e.target.value)}
        />
      </label>
      <div className="flex flex-wrap gap-2">
        <PickPill kind="model" chat="" />
        <PickPill kind="effort" chat="" />
      </div>
      <button
        className="h-13 rounded-2xl bg-accent text-lg font-semibold text-on-accent disabled:opacity-40"
        disabled={!text.trim()}
        onClick={start}
      >
        {t("phone.start")}
      </button>
    </Sheet>
  );
}

/** The machine the phone is paired with, as it says; the list asks it again here. */
export function SettingsSheet({ onClose }: { onClose: () => void }) {
  const { t } = useT();
  const server = usePhoneStore(s => s.server);
  const busy = usePhoneStore(s => s.busy);
  const row = (label: string, value: string) => (
    <div className="flex min-h-11 items-center justify-between gap-3 border-b border-separator last:border-b-0">
      <span className="text-secondary">{label}</span>
      <span className="font-medium">{value}</span>
    </div>
  );
  return (
    <Sheet onClose={onClose}>
      <div className="flex items-center justify-between">
        <span className="min-w-16" />
        <h2 className="text-lg font-semibold">{t("phone.settingsTitle")}</h2>
        <button
          className="flex h-11 min-w-16 items-center justify-end text-base font-semibold text-accent-text"
          onClick={onClose}
        >
          {t("phone.done")}
        </button>
      </div>
      {server ? (
        <div className="flex flex-col">
          {row(t("phone.machine"), server.host)}
          {row(t("phone.version"), server.version)}
          {row(t("phone.vault"), t(server.mirror_open ? "phone.vaultStateOpen" : "phone.vaultStateLocked"))}
        </div>
      ) : null}
      <button
        className="h-11 rounded-xl border border-separator-strong font-semibold disabled:opacity-50"
        disabled={busy}
        onClick={refresh}
      >
        {t("phone.retry")}
      </button>
    </Sheet>
  );
}

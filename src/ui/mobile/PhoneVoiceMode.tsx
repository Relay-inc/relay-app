import { endVoiceMode, talkNow, useVoiceModeStore } from "../../application/mobile/voice-mode";
import { Icon } from "../components/Icon";
import { useT } from "../hooks/useT";
import { VoiceProblem } from "./PhoneParts";

/** Voice mode (beta): hands-free talk with the open conversation, over it like a subagent's page. Big targets, few
 *  words: it is meant for a phone in a pocket, a bike mount or a car holder. */
export function PhoneVoiceMode({ title }: { title: string }) {
  const { t } = useT();
  const phase = useVoiceModeStore(s => s.phase);
  const heard = useVoiceModeStore(s => s.heard);
  const said = useVoiceModeStore(s => s.said);
  const status =
    phase === "listening"
      ? t("phone.voiceMode.listening")
      : phase === "working"
        ? t("phone.voiceMode.working")
        : t("phone.voiceMode.speaking");
  return (
    <div className="absolute inset-0 z-10 flex flex-col gap-5 bg-bg px-5 pt-4 pb-[max(env(safe-area-inset-bottom),1.25rem)]">
      <header className="flex flex-col gap-1">
        <span className="inline-flex items-center gap-2 text-sm text-secondary">
          <Icon name="headphones" className="glyph size-4" />
          {t("phone.voiceMode.title")}
        </span>
        <h1 className="truncate text-2xl font-bold">{title}</h1>
      </header>
      <div className="flex min-h-0 flex-1 flex-col justify-end gap-3 overflow-y-auto" aria-live="polite">
        {heard ? (
          <p className="max-w-[85%] self-end rounded-3xl rounded-br-md bg-accent px-4 py-2.5 text-on-accent">{heard}</p>
        ) : null}
        {said && phase !== "listening" ? (
          <p className="max-w-[90%] self-start rounded-3xl rounded-bl-md border border-separator px-4 py-2.5">{said}</p>
        ) : null}
      </div>
      <VoiceProblem />
      <p className="text-center text-lg font-medium">
        {phase === "working" ? <span className="spinner mr-2 inline-block size-4 align-middle" /> : null}
        {status}
      </p>
      <p className="text-center text-sm text-secondary">{t("phone.voiceMode.help")}</p>
      <div className="flex items-center gap-3">
        <button
          className="h-16 flex-1 rounded-full bg-accent text-lg font-semibold text-on-accent disabled:opacity-40"
          disabled={phase === "listening"}
          onClick={() => void talkNow()}
        >
          {t("phone.voiceMode.talk")}
        </button>
        <button
          className="grid size-16 flex-none place-items-center rounded-full bg-fill-2 text-late"
          aria-label={t("phone.voiceMode.end")}
          onClick={() => void endVoiceMode()}
        >
          <Icon name="close" className="glyph size-6 stroke-2" />
        </button>
      </div>
    </div>
  );
}

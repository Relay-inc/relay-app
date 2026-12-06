import { useState } from "react";
import { useNavigationStore } from "../../application/navigation/store";
import { pair, refresh, scanToPair, usePhoneStore } from "../../application/mobile/phone";
import { Icon } from "../components/Icon";
import { useT } from "../hooks/useT";
import { Conversation } from "./PhoneConversation";
import { List } from "./PhoneList";
import mark from "../assets/relay-mark.svg";

/** Relay on a phone (design: Relay Mobile, claude.ai/design): pairing, the laptop's conversations on the machine with
 *  what waits on you on top, one conversation in the desktop's own view with its card docked underneath, and a sheet
 *  to start a new one. Light and dark follow the phone. */
export function PhoneApp() {
  const paired = usePhoneStore(s => s.paired);
  const selected = useNavigationStore(s => s.selected);
  return (
    <div className="flex h-full flex-col bg-bg pt-[env(safe-area-inset-top)] text-base text-label">
      {paired === null ? (
        <Starting />
      ) : !paired ? (
        <Pairing />
      ) : selected ? (
        <Conversation key={selected} id={selected} />
      ) : (
        <List />
      )}
    </div>
  );
}

// while it finds out whether it is paired (a cold start reaches the machine first); when the machine does not answer
// it says so, with a way to try again
function Starting() {
  const { t } = useT();
  const unreachable = usePhoneStore(s => s.unreachable);
  const busy = usePhoneStore(s => s.busy);
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-6 px-8">
      <img src={mark} alt="Relay" className="h-12 w-10" />
      {unreachable ? (
        <>
          <div className="flex flex-col items-center gap-2 text-center">
            <h1 className="text-xl font-semibold">{t("phone.unreachable")}</h1>
            <p className="text-secondary">{t("phone.unreachableHelp")}</p>
            <p className="text-xs break-words text-tertiary">{unreachable}</p>
          </div>
          <button
            className="inline-flex h-11 min-w-36 items-center justify-center gap-2 rounded-2xl bg-accent px-5 font-semibold text-on-accent disabled:opacity-50"
            disabled={busy}
            onClick={refresh}
          >
            {busy ? <span className="spinner" /> : null}
            {t("phone.retry")}
          </button>
        </>
      ) : (
        <span className="spinner size-5" />
      )}
    </div>
  );
}

function Pairing() {
  const { t } = useT();
  const error = usePhoneStore(s => s.error);
  const busy = usePhoneStore(s => s.busy);
  const [line, setLine] = useState("");
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto px-6 pt-14 pb-[max(env(safe-area-inset-bottom),2rem)]">
      <img src={mark} alt="Relay" className="h-9 w-7.5" />
      <div className="flex flex-col gap-2">
        <h1 className="text-3xl leading-tight font-bold tracking-tight">{t("phone.pairTitle")}</h1>
        <p className="text-secondary">{t("phone.pairHelp")}</p>
      </div>
      <ol className="flex flex-col gap-3.5">
        {[t("phone.step1"), t("phone.step2"), t("phone.step3")].map((step, i) => (
          <li key={i} className="flex items-start gap-3.5">
            <span className="grid size-6 flex-none place-items-center rounded-full bg-fill-2 text-sm font-semibold text-secondary">
              {i + 1}
            </span>
            <span>{step}</span>
          </li>
        ))}
      </ol>
      <span className="flex-1" />
      {error ? <p className="phone-error">{error}</p> : null}
      <button
        className="inline-flex h-13 items-center justify-center gap-2.5 rounded-2xl bg-accent text-lg font-semibold text-on-accent disabled:opacity-50"
        disabled={busy}
        onClick={scanToPair}
      >
        {busy ? <span className="spinner" /> : <Icon name="qr" className="glyph size-5" />}
        {t(busy ? "phone.pairing" : "phone.scan")}
      </button>
      <details className="group flex flex-col">
        <summary className="flex h-11 cursor-pointer list-none items-center justify-center font-medium text-accent-text group-open:hidden">
          {t("phone.paste")}
        </summary>
        <div className="flex flex-col gap-3">
          <label className="flex flex-col gap-2">
            <span className="pl-1 text-sm text-tertiary">{t("phone.line")}</span>
            <textarea
              className="min-h-24 resize-none rounded-2xl bg-well px-4 py-3.5 font-mono text-sm break-all outline-none placeholder:text-tertiary focus:ring-3 focus:ring-accent-soft"
              autoCapitalize="off"
              autoCorrect="off"
              spellCheck={false}
              placeholder="relay://…"
              value={line}
              onChange={e => setLine(e.target.value)}
            />
          </label>
          <button
            className="h-11 rounded-2xl bg-fill-2 font-semibold disabled:opacity-50"
            disabled={busy || !line.trim()}
            onClick={() => pair(line)}
          >
            {t("phone.pair")}
          </button>
        </div>
      </details>
    </div>
  );
}

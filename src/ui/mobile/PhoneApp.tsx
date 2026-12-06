import { useNavigationStore } from "../../application/navigation/store";
import { useEffect } from "react";
import { onPhoneLink, refresh, usePhoneStore } from "../../application/mobile/phone";
import { useT } from "../hooks/useT";
import { Conversation } from "./PhoneConversation";
import { List } from "./PhoneList";
import { PairActions } from "./PhoneParts";
import mark from "../assets/relay-mark.svg";

/** Relay on a phone (design: Relay Mobile, claude.ai/design): pairing, the laptop's conversations on the machine with
 *  what waits on you on top, one conversation in the desktop's own view with its card docked underneath, and a sheet
 *  to start a new one. Light and dark follow the phone. */
export function PhoneApp() {
  const paired = usePhoneStore(s => s.paired);
  const selected = useNavigationStore(s => s.selected);
  useEffect(() => {
    document.addEventListener("click", onPhoneLink);
    return () => document.removeEventListener("click", onPhoneLink);
  }, []);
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
      <PairActions />
    </div>
  );
}

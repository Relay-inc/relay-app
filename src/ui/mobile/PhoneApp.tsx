import { useNavigationStore } from "../../application/navigation/store";
import { useConversationsStore } from "../../application/conversations/store";
import { Fragment, useEffect } from "react";
import { onPhoneLink, refresh, setTab, usePhoneStore } from "../../application/mobile/phone";
import { openCapture, useCaptureStore } from "../../application/mobile/capture";
import { checkShare, useShareStore } from "../../application/mobile/share";
import { useWorkStore } from "../../application/mobile/work";
import { waitingIn } from "../../domain/mobile/work";
import { useT } from "../hooks/useT";
import { Conversation } from "./PhoneConversation";
import { PhoneAgent } from "./PhoneAgent";
import { List } from "./PhoneList";
import { PairActions } from "./PhoneParts";
import { Icon } from "../components/Icon";
import { ImageZoom } from "../components/ImageZoom";
import { LockScreen } from "./PhoneLock";
import { useLockStore } from "../../application/mobile/lock";
import { Share } from "./PhoneShare";
import { Review } from "./PhoneReview";
import { Today } from "./PhoneToday";
import { Wrapup } from "./PhoneWrapup";
import { useTodayStore } from "../../application/mobile/today";
import { CaptureSheet } from "./PhoneCapture";
import { RecordScreen } from "./PhoneRecord";
import { useRecordStore } from "../../application/mobile/record";
import { tick } from "../components/copy";
import mark from "../assets/relay-mark.svg";

// a code block's copy button (shared/markdown.ts), through the webview: the phone app has no copy command of its own
function onCopy(e: MouseEvent) {
  const button = e.target instanceof Element ? e.target.closest("[data-copy]") : null;
  const code = button?.closest(".codeblock")?.querySelector("pre")?.innerText;
  if (button && code) navigator.clipboard.writeText(code).then(() => tick(button), console.error);
}

/** Relay on a phone (design: Relay Mobile, claude.ai/design): pairing, the laptop's conversations on the machine with
 *  what waits on you on top, one conversation in the desktop's own view with its card docked underneath, and a sheet
 *  to start a new one. Light and dark follow the phone. */
export function PhoneApp() {
  const paired = usePhoneStore(s => s.paired);
  const selected = useNavigationStore(s => s.selected);
  const agentPage = useNavigationStore(s => s.agentPage);
  const sharing = useShareStore(s => !!s.share);
  const capturing = useCaptureStore(s => s.open);
  const reviewing = useWorkStore(s => s.review);
  const recording = useRecordStore(s => s.phase !== "idle");
  const wrapping = useTodayStore(s => !!s.wrap);
  const tab = usePhoneStore(s => s.tab);
  const covered = useLockStore(s => s.locked || (s.mode === "app" && s.away));
  useEffect(() => {
    document.addEventListener("click", onPhoneLink);
    document.addEventListener("click", onCopy);
    return () => {
      document.removeEventListener("click", onPhoneLink);
      document.removeEventListener("click", onCopy);
    };
  }, []);
  // what another app shares to Relay (Android's share sheet): at start, and while it runs (a share brings it up)
  useEffect(() => {
    void checkShare();
    const timer = setInterval(checkShare, 1000);
    return () => clearInterval(timer);
  }, []);
  return (
    <>
      {covered ? <LockScreen /> : null}
      {/* covered, not closed: what was open and half typed is there again after the unlock */}
      <div
        data-phone
        inert={covered}
        className={`flex h-full flex-col bg-bg pt-[env(safe-area-inset-top)] text-base text-label ${covered ? "invisible" : ""}`}
      >
        {paired === null ? (
          <Starting />
        ) : !paired ? (
          <Pairing />
        ) : recording ? (
          <RecordScreen />
        ) : sharing ? (
          <Share />
        ) : reviewing ? (
          <Review key={reviewing} id={reviewing} />
        ) : selected ? (
          // a subagent's page lies over its conversation, which stays as it was: its scroll, the mic, what is typed
          <div className="relative flex min-h-0 flex-1 flex-col">
            <div className="contents" inert={!!agentPage}>
              <Conversation key={selected} id={selected} />
            </div>
            {agentPage ? <PhoneAgent key={agentPage} id={agentPage} /> : null}
          </div>
        ) : wrapping ? (
          <Wrapup />
        ) : (
          // the screens on the bottom bar; a later one (Today, …) is one more branch here
          <>
            {tab === "today" ? <Today /> : <List />}
            <TabBar />
            {capturing ? <CaptureSheet /> : null}
          </>
        )}
        <ImageZoom />
      </div>
    </>
  );
}

/** Now · Chats · Capture (the round mic: a sheet, not a screen) · Today · Work; a badge on Now counts what waits on the user, one
 *  on Work the pipeline's tickets that need a person and its PRs to review. */
function TabBar() {
  const { t } = useT();
  const tab = usePhoneStore(s => s.tab);
  const closed = usePhoneStore(s => s.closed);
  const waiting = useConversationsStore(s => s.pendingList.filter(card => !closed.includes(card.project)).length);
  const work = useWorkStore(s => waitingIn(s.work));
  const tabs = [
    { id: "now", icon: "bell", label: t("phone.tabNow"), badge: waiting },
    { id: "chats", icon: "chat", label: t("phone.tabChats"), badge: 0 },
    { id: "today", icon: "cal", label: t("phone.tabToday"), badge: 0 },
    { id: "work", icon: "workflow", label: t("phone.tabWork"), badge: work },
  ] as const;
  return (
    <nav className="flex flex-none border-t border-separator bg-bg pb-[env(safe-area-inset-bottom)]">
      {tabs.map((item, i) => (
        <Fragment key={item.id}>
          {i === 2 ? (
            <div className="flex flex-1 items-center justify-center">
              <button
                className="grid size-12 place-items-center rounded-full bg-accent text-on-accent shadow-lg"
                aria-label={t("phone.capture.title")}
                onClick={openCapture}
              >
                <Icon name="mic" className="glyph size-6 stroke-2" />
              </button>
            </div>
          ) : null}
          <button
            aria-current={tab === item.id ? "page" : undefined}
            className={`relative flex h-14 flex-1 flex-col items-center justify-center gap-0.5 text-xs font-medium ${tab === item.id ? "text-accent-text" : "text-secondary"}`}
            onClick={() => setTab(item.id)}
          >
            <Icon name={item.icon} className="glyph size-5.5" />
            {item.label}
            {item.badge ? (
              <span className="absolute top-1.5 left-1/2 ml-2 grid min-w-4.5 place-items-center rounded-full bg-late px-1 text-[11px] leading-4.5 font-semibold text-on-accent">
                {item.badge}
              </span>
            ) : null}
          </button>
        </Fragment>
      ))}
    </nav>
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

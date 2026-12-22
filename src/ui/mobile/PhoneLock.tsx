import { useState } from "react";
import { setLock, unlock, useLockStore } from "../../application/mobile/lock";
import type { LockMode } from "../../domain/mobile/lock";
import { useT } from "../hooks/useT";
import { Label } from "./PhoneParts";
import mark from "../assets/relay-mark.svg";

/** Over everything while Relay is locked, or in the background (what the app switcher then has). */
export function LockScreen() {
  const { t } = useT();
  const asking = useLockStore(s => s.asking);
  const locked = useLockStore(s => s.locked);
  return (
    <div className="fixed inset-0 z-50 flex flex-col items-center justify-center gap-6 bg-bg px-8">
      <img src={mark} alt="Relay" className="h-12 w-10" />
      {locked && !asking ? (
        <button
          className="h-11 min-w-36 rounded-2xl bg-accent px-5 font-semibold text-on-accent"
          onClick={() => void unlock()}
        >
          {t("phone.lock.open")}
        </button>
      ) : null}
    </div>
  );
}

const MODES: LockMode[] = ["off", "approve", "app"];

/** Settings › Lock: off, before approving, or the whole app. Every change asks for the user first. */
export function LockSetting() {
  const { t } = useT();
  const mode = useLockStore(s => s.mode) ?? "off";
  const [problem, setProblem] = useState("");
  const pick = async (next: LockMode) => {
    if (next !== mode) setProblem(await setLock(next));
  };
  return (
    <div className="flex flex-col gap-2">
      <Label>{t("phone.lock.title")}</Label>
      <div
        role="radiogroup"
        aria-label={t("phone.lock.title")}
        className="grid grid-cols-3 gap-1 rounded-xl bg-well p-1"
      >
        {MODES.map(id => (
          <button
            key={id}
            role="radio"
            aria-checked={mode === id}
            className={`h-11 rounded-lg text-sm ${mode === id ? "bg-raised font-semibold shadow-sm" : "text-secondary"}`}
            onClick={() => void pick(id)}
          >
            {t(`phone.lock.${id}`)}
          </button>
        ))}
      </div>
      <p className="text-sm text-secondary">{t(`phone.lock.${mode}Help`)}</p>
      {problem ? <p className="phone-error">{problem}</p> : null}
    </div>
  );
}

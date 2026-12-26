import { useState } from "react";
import { useT } from "../../hooks/useT";
import { buttonClass } from "./blocks";

/** A button for what cannot be undone: a click asks first (`ask`, "Sure?" without it), with the same button to go on and
 *  Cancel. */
export function SureButton({
  label,
  name,
  ask,
  variant = "danger",
  disabled = false,
  onSure,
}: {
  label: string;
  name?: string; // the accessible name, when `label` alone does not say what it is about
  ask?: string;
  variant?: "danger" | "plain" | "ghost";
  disabled?: boolean;
  onSure: () => unknown;
}) {
  const { t } = useT();
  const [asking, setAsking] = useState(false);
  if (!asking)
    return (
      <button className={buttonClass(variant)} aria-label={name} disabled={disabled} onClick={() => setAsking(true)}>
        {label}
      </button>
    );
  return (
    <>
      <span className="text-xs text-s-muted">{ask ?? t("cplug.sure")}</span>
      <button
        className={buttonClass("dangerSolid")}
        aria-label={name}
        disabled={disabled}
        onClick={() => {
          setAsking(false);
          void onSure();
        }}
      >
        {label}
      </button>
      <button className={buttonClass("ghost")} onClick={() => setAsking(false)}>
        {t("mc.cancel")}
      </button>
    </>
  );
}

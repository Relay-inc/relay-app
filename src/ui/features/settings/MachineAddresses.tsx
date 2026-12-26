import { useState } from "react";
import type { Machine } from "../../../domain/settings/types";
import { addressKind, machineHosts, type AddressKind } from "../../../domain/settings/machines";
import { addMachineAddress, removeMachineAddress } from "../../../application/settings/machines-page";
import { useT } from "../../hooks/useT";
import { buttonClass, ERROR_MESSAGE, FIELD, PILL } from "./blocks";

export const ADDRESS_KIND_KEY = {
  lan: "mc.addrLan",
  tailscale: "mc.addrTailscale",
  internet: "mc.addrInternet",
} as const satisfies Record<AddressKind, string>;

/** The addresses of a machine in the order they are tried, each labelled from the address itself, with the one that
 *  answered marked (`via`, once the machine has been checked), a remove button (not on the last one) and Add address. */
export function MachineAddresses({ machine, via }: { machine: Machine; via?: string }) {
  const { t } = useT();
  const hosts = machineHosts(machine);
  const [adding, setAdding] = useState(false);
  const [input, setInput] = useState("");
  const [error, setError] = useState("");
  const close = () => {
    setAdding(false);
    setInput("");
    setError("");
  };
  const add = async () => {
    const problem = await addMachineAddress(machine, input);
    if (problem) setError(problem);
    else close();
  };
  return (
    <div className="grid gap-1">
      {hosts.map(host => (
        <div key={host} className="flex items-center gap-2">
          <span className="font-mono text-xs text-s-fg">{host}</span>
          <span className={PILL}>{t(ADDRESS_KIND_KEY[addressKind(host)])}</span>
          {hosts.length > 1 && via === host ? <span className="text-xs text-s-ok">✓ {t("mc.addrInUse")}</span> : null}
          {hosts.length > 1 ? (
            <button
              className={`${buttonClass("ghost", true)} ml-auto`}
              aria-label={t("mc.addrRemove", { host })}
              onClick={() => removeMachineAddress(machine, host)}
            >
              ✕
            </button>
          ) : null}
        </div>
      ))}
      {adding ? (
        <div className="flex items-center gap-2">
          <input
            autoFocus
            className={`${FIELD} min-w-0 flex-1 font-mono`}
            placeholder={t("mc.addrPlaceholder")}
            aria-label={t("mc.addrAdd")}
            spellCheck={false}
            value={input}
            onChange={e => {
              setInput(e.target.value);
              setError("");
            }}
            onKeyDown={e => {
              if (e.key === "Enter" && input.trim()) add();
              if (e.key !== "Escape") return;
              e.preventDefault(); // the window closes on an Escape nobody took
              close();
            }}
          />
          <button className={buttonClass("plain")} disabled={!input.trim()} onClick={add}>
            {t("mc.addrSave")}
          </button>
          <button className={buttonClass("ghost")} onClick={close}>
            {t("mc.cancel")}
          </button>
        </div>
      ) : (
        <button className={`${buttonClass("ghost")} justify-self-start`} onClick={() => setAdding(true)}>
          + {t("mc.addrAdd")}
        </button>
      )}
      {error ? <span className={ERROR_MESSAGE}>{error}</span> : null}
    </div>
  );
}

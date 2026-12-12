import { useState } from "react";
import type { Machine, OrgConvertCheck } from "../../../domain/settings/types";
import { pickServer } from "../../../application/settings/servers";
import { useSettingsStore } from "../../../application/settings/store";
import { checkConvert, convertToOrg } from "../../../application/settings/teams";
import { useT } from "../../hooks/useT";
import { buttonClass, ERROR_MESSAGE, FIELD, HINT } from "./blocks";

const ROLE = { admin: "set.sharedAdmin", member: "set.sharedMember", reader: "set.sharedReader" } as const;
const CARD = "grid min-w-0 gap-3 rounded-xl border border-s-border bg-raised px-3.5 py-3";

/** Make it an organisation (relay-server team.rs `convert`): a workspaces-only server this Mac is a workspace admin of
 *  becomes an organisation in place. The workspaces stay; their keys go to the server, every other device gets the
 *  address of its account (or goes), and this Mac's account is its admin. Then the organisation is picked. */
export function OrgConvert({ machine }: { machine: Machine }) {
  const { t } = useT();
  const key = `convert:${machine.fp}`;
  const busy = useSettingsStore(s => !!s.shared.busy[key]);
  const message = useSettingsStore(s => s.shared.messages[key]);
  const [check, setCheck] = useState<OrgConvertCheck | null>(null);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [devices, setDevices] = useState<Record<string, string>>({});
  const [sure, setSure] = useState(false);
  const open = async () => setCheck(await checkConvert(machine.fp));
  const error = message && !message.ok ? <span className={ERROR_MESSAGE}>{message.text}</span> : null;
  if (!check)
    return (
      <section className={CARD}>
        <div className="grid gap-1">
          <h2 className="text-[13px] font-semibold text-s-fg">{t("srv.convertTitle")}</h2>
          <p className="text-xs leading-relaxed text-s-muted">{t("srv.convertLead")}</p>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <button className={buttonClass()} disabled={busy} onClick={() => void open()}>
            {t("srv.convertStart")}
          </button>
          {busy ? <span className="spinner"></span> : null}
          {error}
        </div>
      </section>
    );
  const me = check.me.toLowerCase();
  const others = check.devices.filter(d => d.fp.toLowerCase() !== me);
  const notHere = check.workspaces.filter(w => !w.here).map(w => w.name);
  const roles = (fp: string) =>
    check.workspaces
      .flatMap(w =>
        w.members
          .filter(m => m.fp === fp)
          .map(m => `${w.name} · ${t(ROLE[m.role as keyof typeof ROLE] ?? "set.sharedMember")}`),
      )
      .join(", ");
  const ready = !!email.trim() && sure && notHere.length === 0 && !busy;
  const go = async () => {
    const all = Object.fromEntries(others.filter(d => !d.phone).map(d => [d.fp, (devices[d.fp] ?? "").trim()]));
    if (await convertToOrg(machine.fp, name, email, all)) pickServer(`org:${machine.fp.toLowerCase()}`);
  };
  const field = (id: string, label: string, value: string, set: (v: string) => void, placeholder = "") => (
    <div className="grid gap-1">
      <label htmlFor={id} className="text-xs text-s-muted">
        {label}
      </label>
      <input
        id={id}
        className={FIELD}
        spellCheck={false}
        placeholder={placeholder}
        value={value}
        onChange={e => set(e.target.value)}
      />
    </div>
  );
  return (
    <section className={CARD}>
      <div className="grid gap-1">
        <h2 className="text-[13px] font-semibold text-s-fg">{t("srv.convertTitle")}</h2>
        <p className="text-xs leading-relaxed text-s-muted">{t("srv.convertKeys")}</p>
      </div>
      <div className="flex flex-wrap gap-4">
        {field("org-convert-name", t("srv.convertName"), name, setName, machine.name)}
        {field("org-convert-email", t("srv.convertEmail"), email, setEmail, "you@example.com")}
      </div>
      <div className="grid gap-1.5">
        <h3 className="text-xs font-medium text-s-fg">{t("srv.convertDevices")}</h3>
        <span className={HINT}>{t("srv.convertDevicesHelp")}</span>
        {others.length === 0 ? <span className="text-xs text-s-faint">{t("srv.convertNoDevices")}</span> : null}
        <ul className="grid">
          {others.map(d => (
            <li
              key={d.fp}
              className="flex flex-wrap items-center gap-x-3 gap-y-1 border-t border-s-border py-2 first:border-t-0"
            >
              <div className="grid min-w-0 flex-1 gap-0.5">
                <span className="truncate text-[13px] text-s-fg">{d.name}</span>
                <span className="truncate text-xs text-s-muted">{roles(d.fp) || t("srv.convertNoWorkspace")}</span>
              </div>
              {d.phone ? (
                <span className="text-xs text-s-faint">{t("srv.convertPhone")}</span>
              ) : (
                <div className="flex items-center gap-2">
                  <input
                    aria-label={t("srv.convertAddressOf", { name: d.name })}
                    className={FIELD}
                    spellCheck={false}
                    placeholder="name@example.com"
                    value={devices[d.fp] ?? ""}
                    onChange={e => setDevices({ ...devices, [d.fp]: e.target.value })}
                  />
                  {(devices[d.fp] ?? "").trim() ? null : (
                    <span className="w-16 text-xs text-s-faint">{t("srv.convertGoes")}</span>
                  )}
                </div>
              )}
            </li>
          ))}
        </ul>
      </div>
      {notHere.length ? (
        <span className={ERROR_MESSAGE}>{t("srv.convertNotHere", { names: notHere.join(", ") })}</span>
      ) : null}
      <span className={HINT}>{t("srv.convertMacs")}</span>
      <label className="flex items-center gap-2 text-xs text-s-fg">
        <input type="checkbox" checked={sure} onChange={e => setSure(e.target.checked)} />
        {t("srv.convertConfirm")}
      </label>
      <div className="flex flex-wrap items-center gap-3">
        <button className={buttonClass("primary")} disabled={!ready} onClick={() => void go()}>
          {t("srv.convertGo")}
        </button>
        <button className={buttonClass("ghost")} disabled={busy} onClick={() => setCheck(null)}>
          {t("pop.cancel")}
        </button>
        {busy ? <span className="spinner"></span> : null}
        {error}
      </div>
    </section>
  );
}

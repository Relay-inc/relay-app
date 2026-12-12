import { useState, type ReactNode } from "react";
import type { TeamServer, TeamSso } from "../../../domain/settings/types";
import { ENTRA, GOOGLE_ISSUER } from "../../../domain/settings/types";
import { useSettingsStore } from "../../../application/settings/store";
import { setTeamSso } from "../../../application/settings/teams";
import { openLink } from "../../../application/settings/window";
import { Html } from "../../components/Html";
import { Icon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { BUTTON_GLYPH, buttonClass, ERROR_MESSAGE, FIELD, HINT } from "./blocks";
import { CommandBlock } from "./MachineSetup";

type Provider = "" | "google" | "entra";
const providerOf = (sso: TeamSso | null | undefined): Provider =>
  !sso ? "" : sso.issuer.startsWith(ENTRA) ? "entra" : "google";
const NAMES: Record<Provider, string> = { "": "", google: "Google", entra: "Microsoft" };
const GOOGLE_CONSOLE = "https://console.cloud.google.com/apis/credentials";
const ENTRA_CENTER = "https://entra.microsoft.com/";
const CARD = "grid min-w-0 gap-1.5 rounded-xl border border-s-border bg-raised px-3.5 py-3";
const LIST = "grid min-w-0 rounded-xl border border-s-border bg-raised";

/** How people add a new device, on Settings: a link from an admin (invite links only), Google or one Microsoft Entra
 *  tenant, as a choice of three in one list. Picking another than the one that is on opens the steps in the provider's
 *  console under it, each field where its value is found, then Save, with what to know as a few lines below; the one
 *  that is on opens them with Change. One sign-in at a time: saving another turns the current one off. */
export function OrgSignIn({ team }: { team: TeamServer }) {
  const { t, th } = useT();
  const o = useSettingsStore(s => s.team.overview[team.fp]);
  const busy = useSettingsStore(s => !!s.shared.busy[`team:${team.fp}`]);
  const message = useSettingsStore(s => s.shared.messages[`team:${team.fp}`]);
  const sso = o?.sso ?? null;
  const current = providerOf(sso);
  const [provider, setProvider] = useState<Provider>(current);
  const [client, setClient] = useState(sso?.client ?? "");
  const [tenant, setTenant] = useState(current === "entra" ? sso!.issuer.slice(ENTRA.length, -5) : "");
  const [domains, setDomains] = useState(sso?.domains.join(", ") ?? "");
  const [changing, setChanging] = useState(false);
  if (!o) return <span className="text-xs text-s-muted">{t("set.sharedAsking")}</span>;
  const pick = (next: Provider) => {
    setProvider(next);
    setChanging(false);
    // another provider's client id is no use here
    if (next !== current) setClient("");
    else setClient(sso?.client ?? "");
  };
  const save = () =>
    void setTeamSso(
      team.fp,
      provider === ""
        ? null
        : provider === "entra"
          ? { issuer: `${ENTRA}${tenant.trim().toLowerCase()}/v2.0`, client: client.trim(), domains: [] }
          : {
              issuer: GOOGLE_ISSUER,
              client: client.trim(),
              domains: domains
                .split(",")
                .map(d => d.trim().toLowerCase())
                .filter(Boolean),
            },
    ).then(() => setChanging(false));
  const ready =
    provider === ""
      ? current !== ""
      : provider === "entra"
        ? !!client.trim() && !!tenant.trim()
        : !!client.trim() && !!domains.trim();
  const option = (id: Provider, title: string, help: string) => (
    <label className="flex cursor-default items-start gap-3 border-t border-s-border px-3.5 py-3 first:border-t-0">
      <input type="radio" name="signin" className="mt-0.5" checked={provider === id} onChange={() => pick(id)} />
      <span className="grid min-w-0 flex-1 gap-0.5">
        <span className="text-[13px] font-medium text-s-fg">{title}</span>
        <span className="text-xs text-s-muted">{help}</span>
        {current === id ? (
          <span className="inline-flex items-center gap-1.5 text-xs text-s-ok">
            <span className="size-1.5 rounded-full bg-s-ok" />
            {id === "google" && sso?.domains.length
              ? t("srv.onDomains", { domains: sso.domains.join(", ") })
              : t("srv.on")}
          </span>
        ) : provider === id && current ? (
          <span className="text-xs text-s-warn">
            {t("srv.turnsOff", { provider: NAMES[current] || t("srv.signinLink") })}
          </span>
        ) : null}
      </span>
      {current === id && id !== "" && provider === id && !changing ? (
        <button className={buttonClass()} onClick={() => setChanging(true)}>
          {t("srv.changeSetup")}
        </button>
      ) : null}
    </label>
  );
  const step = (n: number, title: string, body: ReactNode) => (
    <li className="grid grid-cols-[1.5rem_1fr] gap-2 border-t border-s-border py-3 first:border-t-0">
      <span className="grid size-5 place-items-center rounded-full bg-s-mutedbg text-[11px] font-semibold text-s-fg">
        {n}
      </span>
      <div className="grid min-w-0 gap-1.5">
        <span className="text-[13px] font-medium text-s-fg">{title}</span>
        {body}
      </div>
    </li>
  );
  const field = (id: string, label: string, value: string, set: (v: string) => void, placeholder = "") => (
    <div className="grid gap-1">
      <label htmlFor={id} className="text-xs text-s-muted">
        {label}
      </label>
      <input
        id={id}
        className={`${FIELD} w-full font-mono text-xs`}
        spellCheck={false}
        placeholder={placeholder}
        value={value}
        onChange={e => set(e.target.value)}
      />
    </div>
  );
  const saveRow = (
    <div className="flex flex-wrap items-center gap-3">
      <button className={buttonClass("primary")} disabled={busy || !ready} onClick={save}>
        {provider === ""
          ? t("srv.saveInviteOnly")
          : current && current !== provider
            ? t("srv.saveSwitch", { provider: NAMES[current] })
            : t("set.ssoSave")}
      </button>
      {provider ? <span className="text-xs text-s-muted">{t("srv.noSecret")}</span> : null}
      {message && !message.ok ? <span className={ERROR_MESSAGE}>{message.text}</span> : null}
    </div>
  );
  // the steps show for a choice that is not on yet, or for the one that is on after Change
  const open = provider !== current || changing;
  return (
    <div className="grid min-w-0 gap-3">
      <div className={LIST}>
        {option("", t("srv.signinLink"), t("srv.signinLinkHelp"))}
        {option("google", t("srv.signinGoogle"), t("srv.signinGoogleHelp"))}
        {option("entra", t("srv.signinMicrosoft"), t("srv.signinMicrosoftHelp"))}
      </div>
      {open ? (
        <section className={CARD}>
          {provider === "" ? (
            <>
              <h2 className="text-[13px] font-semibold text-s-fg">{t("srv.signinLink")}</h2>
              <span className="text-xs text-s-muted">{t("srv.inviteOnlyChanges")}</span>
              {current ? saveRow : null}
            </>
          ) : provider === "google" ? (
            <>
              <h2 className="text-[13px] font-semibold text-s-fg">{t("srv.setUpGoogle")}</h2>
              <ol className="grid">
                {step(
                  1,
                  t("srv.googleStep1"),
                  <>
                    <span className="text-xs text-s-muted">{t("srv.googleStep1Help")}</span>
                    <button className={`${buttonClass()} justify-self-start`} onClick={() => openLink(GOOGLE_CONSOLE)}>
                      console.cloud.google.com
                      <Icon name="out" className={BUTTON_GLYPH} />
                    </button>
                  </>,
                )}
                {step(2, t("srv.googleStep2"), <Html className={HINT} html={th("srv.googleStep2Help")} />)}
                {step(3, t("srv.googleStep3"), <Html className={HINT} html={th("srv.googleStep3Help")} />)}
                {step(
                  4,
                  t("srv.pasteClient"),
                  field("google-client", t("set.ssoClient"), client, setClient, "….apps.googleusercontent.com"),
                )}
                {step(
                  5,
                  t("srv.googleStep5"),
                  <>
                    {field("google-domains", t("set.ssoDomains"), domains, setDomains, "example.com")}
                    <span className={HINT}>{t("srv.googleDomainsHelp")}</span>
                  </>,
                )}
                {step(6, t("srv.save"), saveRow)}
              </ol>
            </>
          ) : (
            <>
              <h2 className="text-[13px] font-semibold text-s-fg">{t("srv.setUpEntra")}</h2>
              <ol className="grid">
                {step(
                  1,
                  t("srv.entraStep1"),
                  <>
                    <Html className={HINT} html={th("srv.entraStep1Help")} />
                    <button className={`${buttonClass()} justify-self-start`} onClick={() => openLink(ENTRA_CENTER)}>
                      entra.microsoft.com
                      <Icon name="out" className={BUTTON_GLYPH} />
                    </button>
                  </>,
                )}
                {step(
                  2,
                  t("srv.entraStep2"),
                  <CommandBlock hint={t("srv.entraStep2Help")} command="http://localhost" />,
                )}
                {step(
                  3,
                  t("srv.entraStep3"),
                  <>
                    <span className={HINT}>{t("srv.entraStep3Help")}</span>
                    {field(
                      "entra-client",
                      t("srv.entraClient"),
                      client,
                      setClient,
                      "00000000-0000-0000-0000-000000000000",
                    )}
                  </>,
                )}
                {step(
                  4,
                  t("srv.entraStep4"),
                  <>
                    <span className={HINT}>{t("srv.entraStep4Help")}</span>
                    {field(
                      "entra-tenant",
                      t("set.ssoTenant"),
                      tenant,
                      setTenant,
                      "00000000-0000-0000-0000-000000000000",
                    )}
                  </>,
                )}
                {step(5, t("srv.save"), saveRow)}
              </ol>
            </>
          )}
        </section>
      ) : null}
      {open && provider ? (
        <div className="grid gap-1.5">
          <p className={HINT}>{t("srv.whoDoesThisHelp", { provider: NAMES[provider] })}</p>
          <p className={HINT}>{t("srv.serverNeedsHelp", { host: team.host, provider: NAMES[provider] })}</p>
          {provider === "entra" ? <p className={HINT}>{t("srv.tiedHelp")}</p> : null}
          {current && current !== provider ? (
            <p className={HINT}>{t("srv.oneAtATimeHelp", { from: NAMES[current], to: NAMES[provider] })}</p>
          ) : null}
        </div>
      ) : null}
      <p className={HINT}>{t("srv.newNeedsInvite")}</p>
    </div>
  );
}

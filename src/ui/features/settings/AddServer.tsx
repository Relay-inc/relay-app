import type { ReactNode } from "react";
import type { AddKind } from "../../../application/settings/store";
import { chooseAdd } from "../../../application/settings/servers";
import { useSettingsStore } from "../../../application/settings/store";
import { useT } from "../../hooks/useT";
import { buttonClass } from "./blocks";
import { AddJoin, JoinBox } from "./AddJoin";
import { AddOrg } from "./AddOrg";
import { AddOwn } from "./AddOwn";

/** Add or join: a link someone sent first, then setting one up. `setup`: the organisation server being set up on this
 *  Mac. */
export function AddServer({ setup }: { setup: boolean }) {
  const kind = useSettingsStore(s => s.serversPage.add);
  return (
    <div className="mx-auto grid max-w-240 min-w-0 gap-6 px-8 pt-6 pb-10">
      {setup ? <AddOrg /> : kind === "own" ? <AddOwn /> : kind === "join" ? <AddJoin /> : <Choose />}
    </div>
  );
}

/** "Got a link?" (the Join field, the common case), then two ways to set one up side by side, each with what you
 *  get, who can read it and who sets it up, in a sentence. */
function Choose() {
  const { t } = useT();
  const choice = (kind: AddKind, title: string, about: string, who: string) => (
    <div className="grid min-w-0 flex-1 content-start gap-2.5 rounded-xl border border-s-border bg-raised px-4 py-4">
      <h3 className="text-sm font-semibold text-s-fg">{title}</h3>
      <p className="text-[13px] leading-[1.45] text-s-fg">{about}</p>
      <p className="text-xs text-s-muted">{who}</p>
      <div className="pt-1">
        <button className={buttonClass()} onClick={() => chooseAdd(kind)}>
          {t("srv.setUp")}
        </button>
      </div>
    </div>
  );
  const box = (children: ReactNode) => (
    <section className="grid min-w-0 gap-2.5 rounded-xl bg-s-mutedbg/50 px-4.5 py-4.5">{children}</section>
  );
  return (
    <>
      <h1 className="text-xl font-semibold text-s-fg">{t("srv.add")}</h1>
      {box(<JoinBox label={t("srv.gotLink")} />)}
      <section className="grid min-w-0 gap-2.5">
        <h2 className="text-[13px] font-semibold text-s-fg">{t("srv.orSetUp")}</h2>
        <div className="flex min-w-0 flex-wrap gap-3.5 [&>*]:basis-72">
          {choice("own", t("srv.ownMachine"), t("srv.ownPlain"), t("srv.ownSetup"))}
          {choice("org", t("srv.kindOrgServer"), t("srv.orgPlain"), t("srv.orgSetup"))}
        </div>
      </section>
    </>
  );
}

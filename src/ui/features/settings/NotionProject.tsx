import { linkNotion } from "../../../application/settings/notion";
import { useSettingsStore } from "../../../application/settings/store";
import { useT } from "../../hooks/useT";
import { Field } from "./Field";
import { NotionPicker } from "./NotionPicker";

/** A project's Notion page or database, in its own card while Notion is on: agents read it with
 *  `relay notion.read project=…`. */
export function NotionProject({ name }: { name: string }) {
  const { t } = useT();
  const on = useSettingsStore(s => s.settings.integrations.notion?.on === true);
  const ref = useSettingsStore(s => s.settings.notion?.[name]);
  if (!on) return null;
  return (
    <section className="rounded-xl border border-s-border px-4 py-3">
      <Field label="Notion" hint={t("nt.projectHelp")}>
        <NotionPicker label="Notion" value={ref ?? null} empty={t("bd.none")} onPick={r => linkNotion(name, r)} />
      </Field>
    </section>
  );
}

import { useState } from "react";
import type { Message } from "../../../domain/settings/types";
import { useSettingsStore } from "../../../application/settings/store";
import { addNotionWorkspace, removeNotionWorkspace } from "../../../application/settings/notion";
import { workspacesOf } from "../../../domain/notion/rules";
import { Html } from "../../components/Html";
import { useT } from "../../hooks/useT";
import { buttonClass, FIELD, FOOTER_IN_ROW, HINT_IN_ROW } from "./blocks";
import { Field } from "./Field";
import { Footer } from "./Footer";
import { Section } from "./Section";

/** Notion's page in Integrations: the connected workspaces, each with its own integration token, and a field to add
 *  one. What each may read is what is shared with its integration in Notion; agents' rights are under Agent access. */
export function NotionSettings() {
  const { t, th } = useT();
  // the config itself, not a list made from it: a new array on every read would re-render without end
  const workspaces = workspacesOf(useSettingsStore(s => s.settings.integrations.notion));
  const [token, setToken] = useState("");
  const [message, setMessage] = useState<Message | null>(null);
  const onAdd = async () => {
    setMessage(await addNotionWorkspace(token));
    setToken("");
  };
  return (
    <Section title={t("int.connection")}>
      <Html as="p" className={HINT_IN_ROW} html={th("nt.help")} />
      {workspaces.map((w, i) => (
        <Field key={w.id} label={w.name} hint={i === 0 && workspaces.length > 1 ? t("nt.first") : undefined}>
          <button
            className={buttonClass("plain")}
            aria-label={t("nt.removeWs", { name: w.name })}
            onClick={async () => setMessage(await removeNotionWorkspace(w.id))}
          >
            {t("props.remove")}
          </button>
        </Field>
      ))}
      <Field label={workspaces.length ? t("nt.addAnother") : "Token"} id="notion-token">
        <input
          className={FIELD}
          id="notion-token"
          type="password"
          autoComplete="off"
          placeholder={t("int.tokenPaste")}
          value={token}
          onChange={e => setToken(e.target.value)}
          spellCheck={false}
        />
      </Field>
      <div className={FOOTER_IN_ROW}>
        <Footer message={message}>
          <button className={buttonClass("primary")} disabled={!token.trim()} onClick={onAdd}>
            {t("nt.add")}
          </button>
        </Footer>
      </div>
    </Section>
  );
}

import { useState } from "react";
import type { Message } from "../../../domain/settings/types";
import { useSettingsStore } from "../../../application/settings/store";
import { saveNotion } from "../../../application/settings/notion";
import { Html } from "../../components/Html";
import { useT } from "../../hooks/useT";
import { buttonClass, FIELD, FOOTER_IN_ROW, HINT_IN_ROW } from "./blocks";
import { Field } from "./Field";
import { Footer } from "./Footer";
import { Section } from "./Section";

/** Notion's page in Integrations: an internal integration's token. What it may read is what is shared with it in
 *  Notion; what agents may do with it is under Agent access. */
export function NotionSettings() {
  const { t, th } = useT();
  const hasToken = useSettingsStore(s => !!s.integrations.tokens.notion);
  const [token, setToken] = useState("");
  const [message, setMessage] = useState<Message | null>(null);
  const onSave = async () => {
    setMessage(await saveNotion(token));
    setToken("");
  };
  return (
    <Section title={t("int.connection")}>
      <Html as="p" className={HINT_IN_ROW} html={th("nt.help")} />
      <Field label="Token" id="notion-token">
        <input
          className={FIELD}
          id="notion-token"
          type="password"
          autoComplete="off"
          placeholder={hasToken ? t("int.tokenStored") : t("int.tokenPaste")}
          value={token}
          onChange={e => setToken(e.target.value)}
          spellCheck={false}
        />
      </Field>
      <div className={FOOTER_IN_ROW}>
        <Footer message={message}>
          <button className={buttonClass("primary")} onClick={onSave}>
            {t("set.save")}
          </button>
        </Footer>
      </div>
    </Section>
  );
}

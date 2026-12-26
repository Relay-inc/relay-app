import { useEffect, useState } from "react";
import type { Message } from "../../../domain/settings/types";
import { useSettingsStore } from "../../../application/settings/store";
import {
  addNotionWorkspace,
  NOTION_REDIRECT,
  notionClientStored,
  onNotionSignedIn,
  removeNotionWorkspace,
  saveNotionClient,
  signInWithNotion,
} from "../../../application/settings/notion";
import { workspacesOf } from "../../../domain/notion/rules";
import { Html } from "../../components/Html";
import { useT } from "../../hooks/useT";
import { buttonClass, FIELD, FOOTER_IN_ROW, HINT_IN_ROW } from "./blocks";
import { Field } from "./Field";
import { Footer } from "./Footer";
import { Section } from "./Section";
import { SureButton } from "./SureButton";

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
  // Sign in with Notion: the client of the user's own OAuth connection, then the browser
  const [client, setClient] = useState({ id: "", secret: "" });
  const [stored, setStored] = useState(false);
  const [signIn, setSignIn] = useState<Message | null>(null);
  useEffect(() => {
    notionClientStored().then(setStored);
    const off = onNotionSignedIn(r =>
      setSignIn(
        r.ok
          ? { text: t("nt.oauth.done", { name: r.name ?? "Notion" }), ok: true }
          : { text: r.error ?? "", ok: false },
      ),
    );
    return () => void off.then(stop => stop());
  }, [t]);
  const onSaveClient = async () => {
    const said = await saveNotionClient(client.id, client.secret);
    setSignIn(said);
    if (said.ok) {
      setStored(true);
      setClient({ id: "", secret: "" });
    }
  };
  return (
    <Section title={t("int.connection")}>
      <Html as="p" className={HINT_IN_ROW} html={th("nt.help")} />
      <Html as="p" className={HINT_IN_ROW} html={th("nt.oauth.help", { uri: NOTION_REDIRECT })} />
      <Field label={t("nt.oauth.clientId")} id="notion-client-id">
        <input
          className={FIELD}
          id="notion-client-id"
          autoComplete="off"
          placeholder={stored ? t("int.tokenStored") : ""}
          value={client.id}
          onChange={e => setClient({ ...client, id: e.target.value })}
          spellCheck={false}
        />
      </Field>
      <Field label={t("nt.oauth.clientSecret")} id="notion-client-secret">
        <input
          className={FIELD}
          id="notion-client-secret"
          type="password"
          autoComplete="off"
          placeholder={stored ? t("int.tokenStored") : ""}
          value={client.secret}
          onChange={e => setClient({ ...client, secret: e.target.value })}
          spellCheck={false}
        />
      </Field>
      <div className={FOOTER_IN_ROW}>
        <Footer message={signIn}>
          {(client.id || client.secret) && (
            <button className={buttonClass("plain")} onClick={onSaveClient}>
              {t("set.save")}
            </button>
          )}
          <button
            className={buttonClass("primary")}
            disabled={!stored}
            onClick={async () => setSignIn(await signInWithNotion())}
          >
            {t("nt.oauth.signIn")}
          </button>
        </Footer>
      </div>
      {workspaces.map((w, i) => (
        <Field key={w.id} label={w.name} hint={i === 0 && workspaces.length > 1 ? t("nt.first") : undefined}>
          <SureButton
            variant="plain"
            label={t("props.remove")}
            name={t("nt.removeWs", { name: w.name })}
            onSure={async () => setMessage(await removeNotionWorkspace(w.id))}
          />
        </Field>
      ))}
      <Field label={t("nt.orToken")} hint={t("nt.tokenHelp")} id="notion-token">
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

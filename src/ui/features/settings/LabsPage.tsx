import { automationsOn, filesOn, mentionsOn } from "../../../domain/settings/types";
import { useSettingsStore } from "../../../application/settings/store";
import { saveAutomations, saveFiles, saveMentions } from "../../../application/settings/general-page";
import { go } from "../../../application/settings/window";
import { saveMailExperimental } from "../../../application/settings/integrations";
import { useT } from "../../hooks/useT";
import { BETA_PILL, HINT, PILL } from "./blocks";
import { Section } from "./Section";
import { Switch } from "./Switch";

/** Labs: the features still being tried, each with a switch and chips naming what it changes. */
export function LabsPage() {
  const { t } = useT();
  const files = useSettingsStore(s => filesOn(s.settings));
  const mail = useSettingsStore(s => !!s.settings.mail?.experimental);
  const mentions = useSettingsStore(s => mentionsOn(s.settings));
  const automations = useSettingsStore(s => automationsOn(s.settings));
  const chips = (names: string[]) => (
    <div className="flex flex-wrap gap-1.5">
      {names.map(name => (
        <span key={name} className={PILL}>
          {name}
        </span>
      ))}
    </div>
  );
  return (
    <>
      <p className={`${HINT} -mt-4`}>{t("set.experimentalHelp")}</p>
      <Section
        title={t("set.files")}
        desc={t("set.filesHelp")}
        action={<Switch id="files" on={files} label={t("set.files")} onToggle={saveFiles} />}
      >
        {chips([t("labs.files.sidebar"), t("labs.files.keys")])}
      </Section>
      <Section
        title={t("labs.mail")}
        desc={t("labs.mailHelp")}
        info={t("mail.experimentalHint")}
        action={<Switch id="mailexp" on={mail} label={t("labs.mail")} onToggle={saveMailExperimental} />}
      >
        {chips([t("nav.mail"), t("nav.today"), t("labs.mail.keys")])}
      </Section>
      <Section
        title={
          <span className="inline-flex items-center gap-2">
            {t("labs.mentions")}
            <span className={BETA_PILL}>{t("set.beta")}</span>
          </span>
        }
        desc={t("labs.mentionsHelp")}
        action={<Switch id="mentions" on={mentions} label={t("labs.mentions")} onToggle={saveMentions} />}
      >
        {chips([t("labs.mentions.page"), t("labs.mentions.slack")])}
        {mentions && (
          <button
            className="justify-self-start text-xs text-accent-text hover:underline"
            onClick={() => go("mentions")}
          >
            {t("labs.mentions.open")}
          </button>
        )}
      </Section>
      <Section
        title={
          <span className="inline-flex items-center gap-2">
            {t("labs.automations")}
            <span className={BETA_PILL}>{t("set.beta")}</span>
          </span>
        }
        desc={t("labs.automationsHelp")}
        action={<Switch id="automations" on={automations} label={t("labs.automations")} onToggle={saveAutomations} />}
      >
        {chips([t("labs.automations.sidebar"), t("labs.automations.runs")])}
      </Section>
    </>
  );
}

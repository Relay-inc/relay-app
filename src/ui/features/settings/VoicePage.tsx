import { useEffect, type ReactNode } from "react";
import { useSettingsStore } from "../../../application/settings/store";
import {
  askAccess,
  downloadModel,
  loadAccess,
  loadModels,
  pickModel,
  removeModel,
  saveVoice,
  setFilter,
  useVoicePageStore,
} from "../../../application/settings/voice-page";
import {
  chipsOf,
  diskUsed,
  englishOnly,
  filterLanguage,
  finalModelOf,
  languageCount,
  libraryRows,
  MODEL_MAKERS,
  MODEL_NAMES,
  NEW_MODELS,
  shortcutLabel,
  sizeOf,
  STREAM_MODEL,
  voiceOf,
  type ModelFilter,
  type ShortcutKey,
  type SpeechModelInfo,
  type VoiceMode,
} from "../../../domain/settings/voice";
import type { Key } from "../../../shared/i18n";
import { isMac } from "../../../shared/platform";
import { Icon } from "../../components/Icon";
import { Select } from "../../components/Select";
import { useT } from "../../hooks/useT";
import { go } from "../../../application/settings/window";
import { buttonClass, DEFAULT_PILL, ERROR_MESSAGE, KBD, OPTIONAL_TEXT, SELECT } from "./blocks";
import { Field } from "./Field";
import { Info } from "./Info";
import { Section } from "./Section";
import { Segmented } from "./Segmented";
import { Switch } from "./Switch";

const CHIP =
  "inline-flex h-4.5 items-center rounded-full bg-s-mutedbg px-2 text-[11px] whitespace-nowrap text-s-subtle";
const SMALL_LABEL = "text-xs text-s-muted";
const LINK = "text-accent-text hover:underline";
const TH = "px-3 py-2 text-left text-[11px] font-medium tracking-[.04em] text-s-muted uppercase";
const TD = "border-t border-s-border px-3 py-2.5 align-middle";
const ENGLISH = "en";

/** Voice: the three ways to dictate, each on or off with its key (changed in Shortcuts) and how they record; what
 *  dictation and meetings each use (model, language, their own switches); and the models on this Mac, downloaded or
 *  removed there. The models are asked for each time the page shows, and while one downloads in the background. */
export function VoicePage({ active }: { active: boolean }) {
  const { t, tn, locale } = useT();
  const cfg = useSettingsStore(s => s.settings.voice);
  const voice = voiceOf(cfg);
  const models = useVoicePageStore(s => s.models);
  const diarizer = useVoicePageStore(s => s.diarizer);
  const progress = useVoicePageStore(s => s.progress);
  const errors = useVoicePageStore(s => s.errors);
  const access = useVoicePageStore(s => s.access);
  const filter = useVoicePageStore(s => s.filter);
  useEffect(() => {
    if (active) loadModels();
  }, [active]);
  // a download this page did not start (the speaker model's, or one from before the page opened) is followed by asking
  // again each second
  const background = !!diarizer?.downloading || models.some(m => m.downloading && progress[m.id] === undefined);
  useEffect(() => {
    if (!active || !background) return;
    const timer = setInterval(loadModels, 1000);
    return () => clearInterval(timer);
  }, [active, background]);
  // Accessibility is switched in System Settings: asked again every 2 s while the page shows and it is not allowed
  useEffect(() => {
    if (!active || access) return;
    loadAccess();
    const timer = setInterval(loadAccess, 2000);
    return () => clearInterval(timer);
  }, [active, access]);

  const names = new Intl.DisplayNames([locale], { type: "language" });
  const nameOf = (id: string) => names.of(id) ?? id;
  const size = (mb: number) => {
    const { unit, n } = sizeOf(mb, locale);
    return t(`voice.${unit}`, { n });
  };
  const modelName = (id: string) => MODEL_NAMES[id] ?? id;
  // a model the backend no longer lists is the first one listed, as in src-tauri/src/dictation.rs
  const picked = models.find(model => model.id === voice.model) ?? models[0];
  const meeting = models.find(model => model.id === voice.meetingModel) ?? picked;
  // the final transcript's model, when one is set apart from the live one
  const finalId = finalModelOf(voice);
  const final = finalId ? models.find(model => model.id === finalId) : undefined;
  const lang = filterLanguage(voice.language, typeof navigator === "undefined" ? "" : navigator.language);
  const pct = (model: SpeechModelInfo) => Math.round((progress[model.id] ?? model.progress ?? 0) * 100);
  const downloading = (model: SpeechModelInfo) => progress[model.id] !== undefined || model.downloading;

  // ---- what both cards have
  const languagesOf = (model: SpeechModelInfo | undefined) => [
    { id: "auto", name: t(model?.auto === false ? "voice.langMac" : "voice.langAuto") },
    ...(model?.langs ?? []).map(id => ({ id, name: nameOf(id) })).sort((a, b) => a.name.localeCompare(b.name, locale)),
  ];
  // every model, the downloaded ones first: one that is not here yet downloads when picked
  const here = models.filter(model => model.installed);
  const modelOptions = [...here, ...models.filter(model => !model.installed)].map(model => ({
    id: model.id,
    name: `${modelName(model.id)} · ${size(model.mb)}`,
    group: t(model.installed ? "voice.groupHere" : "voice.groupDownload"),
  }));
  const languagesChip = (model: SpeechModelInfo) => {
    if (englishOnly(model)) return t("voice.onlyLang", { language: nameOf(ENGLISH) });
    const count = tn("voice.langs", model.langs.length);
    return model.langs.includes(lang) ? `${count} · ${nameOf(lang)}` : count;
  };
  // the model's chips, its languages before the last one (whether it hears the language), as the design has them
  const cardChips = (model: SpeechModelInfo | undefined) => {
    if (!model) return null;
    const chips = chipsOf(model);
    const last = chips.pop()!;
    return (
      <div className="flex flex-wrap gap-1.5">
        {chips.map(chip => (
          <span key={chip} className={CHIP}>
            {t(`voice.chip.${chip}`)}
          </span>
        ))}
        <span className={CHIP}>{languagesChip(model)}</span>
        <span className={CHIP}>{t(`voice.chip.${last}`)}</span>
      </div>
    );
  };
  const labelled = (id: string, label: string, control: ReactNode, info?: string) => (
    <div className="grid gap-1">
      <div className="flex items-center gap-1.5">
        <label htmlFor={id} className={SMALL_LABEL} data-search-label>
          {label}
        </label>
        {info && <Info text={info} />}
      </div>
      {control}
    </div>
  );
  const cardHead = (glyph: string, title: string) => (
    <div className="flex items-center gap-2">
      <Icon name={glyph} className="size-4 flex-none fill-none stroke-current stroke-2 glyph text-accent-text" />
      <h3 className="text-[13px] font-semibold text-s-fg">{title}</h3>
    </div>
  );

  // ---- section 1: each way to dictate, its key beside its switch
  const modes = (["both", "hold", "tap"] as const).map(id => [id, t(`voice.mode.${id}`)] as const);
  // a way's key, read-only: Shortcuts owns changing it
  const key = (way: ShortcutKey) => <kbd className={KBD}>{shortcutLabel(voice[way])}</kbd>;
  // pasting needs Accessibility on the Mac; Windows lets any app send Ctrl+V, there is nothing to allow
  const pasteHint =
    voice.pasteOn && isMac() ? (
      <>
        {t("voice.pasteHelp")} {t("voice.accessNeeds")}{" "}
        {access ? (
          <span className="text-s-ok">{t("voice.accessAllowed")}</span>
        ) : (
          <>
            <button className={LINK} onClick={askAccess}>
              {t("voice.accessAsk")}
            </button>{" "}
            {t("voice.accessHelp")}
          </>
        )}
      </>
    ) : (
      t("voice.pasteHelp")
    );

  // ---- section 2: live text only with a model that streams; the switch waits for one, a link picks it
  const streamer = models.find(model => model.id === STREAM_MODEL);
  const sameLangs =
    !!picked &&
    !!streamer &&
    picked.langs.length === streamer.langs.length &&
    picked.langs.every(l => streamer.langs.includes(l));
  const liveHint = (
    <>
      {t("voice.liveTextHelp")}
      {picked && !picked.stream && streamer ? (
        <span className="mt-1.5 block">
          {t("voice.noStream", { model: modelName(picked.id) })}{" "}
          <button className={LINK} onClick={() => pickModel(STREAM_MODEL)}>
            {t("voice.switchStream", { model: modelName(STREAM_MODEL) })}
          </button>{" "}
          {t("voice.switchAbout", {
            what: sameLangs ? t("voice.sameLangs") : tn("voice.langs", streamer.langs.length),
            size: size(streamer.mb),
          })}
        </span>
      ) : null}
    </>
  );
  // the speaker model: here, coming down, or when it will come (with the meeting model, else at the next meeting)
  const speakerState = !diarizer ? null : diarizer.downloading ? (
    <span className="mt-1.5 block">{t("voice.speakerDownloading", { pct: pct(diarizer) })}</span>
  ) : diarizer.installed ? (
    <span className="mt-1.5 block text-s-ok">{t("voice.speakerReady", { size: size(diarizer.mb) })}</span>
  ) : (
    <span className="mt-1.5 block">
      {t(meeting?.installed ? "voice.speakerNextMeeting" : "voice.speakerWithModel", { size: size(diarizer.mb) })}
    </span>
  );

  // ---- section 3: the models table
  const inUse = [picked?.id, meeting?.id, final?.id].filter((id): id is string => !!id);
  const { rows, englishOnly: folded } = libraryRows(models, filter, lang, inUse);
  const used = diskUsed([...models, ...(diarizer ? [diarizer] : [])]);
  const filters: (readonly [ModelFilter, string])[] = [
    ["all", t("voice.filter.all")],
    ["speaks", t("voice.filter.speaks", { language: nameOf(lang) })],
    ["downloaded", t("voice.filter.downloaded")],
  ];
  const tagOf = (id: string) =>
    id === models[0]?.id
      ? t("voice.tag.default")
      : NEW_MODELS.has(id)
        ? t("voice.tag.new")
        : id === "cohere"
          ? t("voice.tag.first")
          : null;
  const status = (model: SpeechModelInfo) => {
    const badges = [
      ...(model.id === picked?.id ? [t("voice.sec.dictation")] : []),
      ...(model.id === meeting?.id ? [t("voice.sec.meetings")] : []),
      ...(model.id === final?.id ? [t("voice.finalModel")] : []),
    ];
    return (
      <div className="flex flex-wrap items-center justify-end gap-1.5">
        {badges.map(badge => (
          <span key={badge} className={DEFAULT_PILL}>
            {badge}
          </span>
        ))}
        {downloading(model) ? (
          <span className="text-xs whitespace-nowrap text-s-muted">{t("voice.downloading", { pct: pct(model) })}</span>
        ) : !model.installed ? (
          <button className={buttonClass()} onClick={() => downloadModel(model.id)}>
            {t("voice.download")}
          </button>
        ) : badges.length ? null : (
          <button className={buttonClass("ghost")} onClick={() => removeModel(model.id)}>
            {t("voice.remove")}
          </button>
        )}
      </div>
    );
  };

  return (
    <div className="@container grid gap-7">
      <Section
        title={t("voice.sec.ways")}
        desc={t("voice.waysHelp")}
        rows
        footer={
          <span className={SMALL_LABEL}>
            {t("voice.keysElsewhere")}{" "}
            <button className={LINK} onClick={() => go("shortcuts")}>
              {t("voice.keysLink")}
            </button>
          </span>
        }
      >
        <Field label={t("voice.on")} id="voiceon" hint={t("voice.onHelp")}>
          {key("shortcut")}
          <Switch id="voiceon" on={voice.on} onToggle={on => saveVoice({ on })} />
        </Field>
        <Field label={t("voice.chat")} id="voicechat" hint={t("voice.chatHelp")}>
          {key("chatShortcut")}
          <Switch id="voicechat" on={voice.chatOn} onToggle={chatOn => saveVoice({ chatOn })} />
        </Field>
        <Field label={t("voice.paste")} id="voicepaste" hint={pasteHint}>
          {key("pasteShortcut")}
          <Switch id="voicepaste" on={voice.pasteOn} onToggle={pasteOn => saveVoice({ pasteOn })} />
        </Field>
        {voice.on || voice.chatOn || voice.pasteOn ? (
          <Field label={t("voice.mode")} hint={t("voice.modeHelp")} className="bg-s-mutedbg/25" wrap>
            <Segmented<VoiceMode>
              label={t("voice.mode")}
              options={modes}
              value={voice.mode}
              onPick={mode => saveVoice({ mode })}
            />
          </Field>
        ) : null}
      </Section>

      <section className="grid min-w-0 grid-cols-1 gap-2.5" data-search-section>
        <h2 className="text-[13px] font-semibold text-s-fg">
          <span data-search-title>{t("voice.sec.uses")}</span>
        </h2>
        <div className="grid min-w-0 grid-cols-1 items-start gap-3.5 @2xl:grid-cols-2">
          <Section rows>
            <div className="grid gap-2.5" data-search-row>
              {cardHead("mic", t("voice.sec.dictation"))}
              {labelled(
                "voicemodel",
                t("voice.model"),
                <Select
                  className={`${SELECT} w-full`}
                  id="voicemodel"
                  options={modelOptions}
                  value={picked?.id ?? ""}
                  onChange={id => pickModel(id)}
                />,
              )}
              {cardChips(picked)}
              {labelled(
                "voicelang",
                t("voice.language"),
                <Select
                  className={`${SELECT} w-full`}
                  id="voicelang"
                  options={languagesOf(picked)}
                  value={voice.language}
                  onChange={language => saveVoice({ language })}
                />,
                t("voice.languageHelp"),
              )}
            </div>
            <Field
              label={
                <>
                  {t("voice.liveText")}
                  <span className={`ml-1.5 rounded-sm border border-s-border px-1 ${OPTIONAL_TEXT}`}>
                    {t("voice.beta")}
                  </span>
                </>
              }
              id="voicelive"
              hint={liveHint}
            >
              <Switch
                id="voicelive"
                on={voice.liveText && !!picked?.stream}
                disabled={!picked?.stream}
                onToggle={liveText => saveVoice({ liveText })}
              />
            </Field>
          </Section>

          <Section rows>
            <div className="grid gap-2.5" data-search-row>
              {cardHead("users", t("voice.sec.meetings"))}
              {labelled(
                "voicemeet",
                t("voice.liveModel"),
                <Select
                  className={`${SELECT} w-full`}
                  id="voicemeet"
                  options={[{ id: "", name: t("voice.sameModel") }, ...modelOptions]}
                  value={voice.meetingModel}
                  onChange={id => pickModel(id, "meetingModel")}
                />,
              )}
              {cardChips(meeting)}
              {labelled(
                "voicefinal",
                t("voice.finalModel"),
                <Select
                  className={`${SELECT} w-full`}
                  id="voicefinal"
                  options={[{ id: "", name: t("voice.sameLive") }, ...modelOptions]}
                  value={final ? final.id : ""}
                  onChange={id => pickModel(id, "finalModel")}
                />,
              )}
              {final ? cardChips(final) : null}
              <p className="text-xs text-s-muted">{t("voice.finalHelp")}</p>
              {labelled(
                "voicemeetlang",
                t("voice.language"),
                <Select
                  className={`${SELECT} w-full`}
                  id="voicemeetlang"
                  options={[{ id: "", name: t("voice.sameModel") }, ...languagesOf(meeting)]}
                  value={voice.meetingLanguage}
                  onChange={meetingLanguage => saveVoice({ meetingLanguage })}
                />,
              )}
            </div>
            <Field
              label={t("voice.diarize")}
              id="voicediar"
              hint={
                <>
                  {t("voice.diarizeHelp")}
                  {voice.diarize ? speakerState : null}
                </>
              }
            >
              <Switch id="voicediar" on={voice.diarize} onToggle={diarize => saveVoice({ diarize })} />
            </Field>
            <Field
              label={t("voice.keepAudio")}
              id="voiceaudio"
              hint={t(isMac() ? "voice.keepAudioHelp" : "voice.keepAudioHelpWin")}
            >
              <Switch id="voiceaudio" on={voice.keepAudio} onToggle={keepAudio => saveVoice({ keepAudio })} />
            </Field>
            <Field label={t("voice.summarize")} id="voicesum" hint={t("voice.summarizeHelp")}>
              <Switch id="voicesum" on={voice.summarize} onToggle={summarize => saveVoice({ summarize })} />
            </Field>
          </Section>
        </div>
      </section>

      <Section
        title={t("voice.sec.library")}
        desc={`${t("voice.libraryHelp")}${used ? ` ${t("voice.used", { size: size(used) })}` : ""}`}
        action={
          <Segmented<ModelFilter> label={t("voice.filter")} options={filters} value={filter} onPick={setFilter} />
        }
        list
        footer={
          folded.length ? (
            <details className="text-xs text-s-muted">
              <summary className="cursor-pointer">
                {t("voice.englishOnly", { n: folded.length, names: folded.map(m => modelName(m.id)).join(", ") })}
              </summary>
              <p className="pt-1.5">{t("voice.englishOnlyHelp", { language: nameOf(lang) })}</p>
            </details>
          ) : null
        }
      >
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-[13px]">
            <thead>
              <tr>
                <th scope="col" className={`${TH} w-[30%]`}>
                  {t("voice.col.model")}
                </th>
                <th scope="col" className={`${TH} w-[28%]`}>
                  {t("voice.col.good")}
                </th>
                <th scope="col" className={`${TH} hidden w-[12%] @2xl:table-cell`}>
                  {t("voice.col.langs")}
                </th>
                <th scope="col" className={`${TH} w-[10%] text-right`}>
                  {t("voice.col.size")}
                </th>
                <th scope="col" className={`${TH} w-[20%]`}>
                  <span className="sr-only">{t("voice.col.status")}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {rows.map(model => (
                <tr key={model.id} data-search-row>
                  <th scope="row" className={`${TD} text-left font-normal`}>
                    <div
                      className="font-semibold whitespace-nowrap text-s-fg"
                      title={t(`voice.desc.${model.id}` as Key)}
                    >
                      {modelName(model.id)}
                    </div>
                    <div className="text-xs whitespace-nowrap text-s-muted">
                      {[MODEL_MAKERS[model.id], tagOf(model.id)].filter(Boolean).join(" · ")}
                    </div>
                    {errors[model.id] ? <div className={ERROR_MESSAGE}>{errors[model.id]}</div> : null}
                  </th>
                  <td className={TD}>
                    <div className="flex flex-wrap gap-1">
                      {chipsOf(model).map(chip => (
                        <span key={chip} className={CHIP}>
                          {t(`voice.chip.${chip}`)}
                        </span>
                      ))}
                    </div>
                  </td>
                  <td className={`${TD} hidden text-s-fg tabular-nums @2xl:table-cell`}>{languageCount(model)}</td>
                  <td className={`${TD} text-right whitespace-nowrap text-s-muted tabular-nums`}>{size(model.mb)}</td>
                  <td className={TD}>{status(model)}</td>
                </tr>
              ))}
              {rows.length ? null : (
                <tr>
                  <td colSpan={5} className={`${TD} text-xs text-s-faint`}>
                    {t("voice.noRows")}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </Section>
    </div>
  );
}

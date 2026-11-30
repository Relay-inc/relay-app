import { useEffect, useState, type FormEvent } from "react";
import {
  addCloudbuild,
  cloudProjects,
  detectCloudbuild,
  removeCloudbuild,
} from "../../../application/settings/cloudbuild";
import { useSettingsStore } from "../../../application/settings/store";
import { placeOf, refsOf, sameRef, type Detected } from "../../../domain/cloudbuild/rules";
import { Select } from "../../components/Select";
import { Icon as AppIcon } from "../../components/Icon";
import { useT } from "../../hooks/useT";
import { BUTTON_GLYPH, ERROR_MESSAGE, FIELD_CHIP, HINT, HINT_IN_ROW, SELECT, buttonClass } from "./blocks";

const SMALL_BUTTON = `${buttonClass()} h-6 px-2 text-xs font-normal`;

/** A project's GCP projects and locations, in its folded-open row while Cloud Build is on: the linked ones (their
 *  triggers show in the Builds tab), a row to add one, and what its Terraform points at that is not linked yet. */
export function CloudbuildProject({ name }: { name: string }) {
  const { t } = useT();
  const on = useSettingsStore(s => s.settings.integrations.cloudbuild?.on === true);
  const raw = useSettingsStore(s => s.settings.cloudbuild?.[name]);
  const linked = refsOf(raw);
  const [options, setOptions] = useState<{ id: string; name: string }[] | null>(null);
  const [found, setFound] = useState<Detected[]>([]);
  const [draft, setDraft] = useState({ project: "", location: "" });
  const [err, setErr] = useState("");
  useEffect(() => {
    if (!on) return;
    cloudProjects().then(
      list => {
        setOptions(list);
        detectCloudbuild(name, list).then(setFound, () => setFound([]));
      },
      e => setErr(String(e?.message ?? e)),
    );
  }, [on, name]);
  if (!on) return null;
  const offered = found.filter(d => !linked.some(r => sameRef(r, d)));
  const add = (e: FormEvent) => {
    e.preventDefault();
    if (addCloudbuild(name, [draft])) setDraft({ project: "", location: "" });
    else setErr(t("cb.invalid"));
  };
  return (
    <div className="flex flex-col gap-2" data-search-row>
      <div>
        <span className="block text-[13px] leading-snug text-s-fg" data-search-label>
          Cloud Build
        </span>
        <div className={HINT}>{t("cb.projectHelp")}</div>
      </div>
      {linked.map(ref => (
        <div key={placeOf(ref)} className="flex items-center gap-2">
          <span className="flex-1 min-w-0 truncate font-mono text-xs">{placeOf(ref)}</span>
          <button
            className={`${buttonClass("ghost", true)} size-7`}
            title={t("cb.remove", { ref: placeOf(ref) })}
            aria-label={t("cb.remove", { ref: placeOf(ref) })}
            onClick={() => void removeCloudbuild(name, ref)}
          >
            <AppIcon name="close" className={`${BUTTON_GLYPH} size-3.5`} />
          </button>
        </div>
      ))}
      <form className="flex flex-wrap items-center gap-2" onSubmit={add}>
        <Select
          className={SELECT}
          aria-label="Cloud Build"
          options={options ?? []}
          value={draft.project}
          empty={options ? t("cb.none") : t("pr.loading")}
          onChange={project => {
            setErr("");
            setDraft(d => ({ ...d, project }));
          }}
        />
        <input
          className={`${FIELD_CHIP} font-mono`}
          aria-label={t("cb.location")}
          placeholder="global"
          spellCheck={false}
          value={draft.location}
          onChange={e => setDraft(d => ({ ...d, location: e.target.value }))}
        />
        <button type="submit" className={SMALL_BUTTON} disabled={!draft.project}>
          {t("cb.add")}
        </button>
      </form>
      {offered.length > 0 && (
        <div className="flex flex-col gap-1.5 rounded-lg bg-s-mutedbg/40 px-3 py-2">
          <div className="flex items-center gap-2">
            <span className="flex-1 text-xs font-medium text-s-muted">{t("cb.found")}</span>
            {offered.length > 1 && (
              <button className={SMALL_BUTTON} onClick={() => addCloudbuild(name, offered)}>
                {t("cb.linkAll")}
              </button>
            )}
          </div>
          {offered.map(d => (
            <div key={placeOf(d)} className="flex items-center gap-2">
              <span className="flex-1 min-w-0 flex flex-col">
                <span className="truncate font-mono text-xs">{placeOf(d)}</span>
                <span className={`${HINT_IN_ROW} truncate`} title={d.sources.join("\n")}>
                  {d.sources[0]}
                  {d.sources.length > 1 ? ` ${t("cb.more", { n: d.sources.length - 1 })}` : ""}
                </span>
              </span>
              <button className={SMALL_BUTTON} onClick={() => addCloudbuild(name, [d])}>
                {t("cb.link")}
              </button>
            </div>
          ))}
        </div>
      )}
      {err && <span className={ERROR_MESSAGE}>{err}</span>}
    </div>
  );
}

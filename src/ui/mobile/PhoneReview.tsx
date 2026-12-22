import { useState } from "react";
import type { Ci } from "../../domain/pipeline/strip";
import { parsePatch } from "../../domain/pull-requests/diff";
import { canMerge, shortPr, type WorkPr } from "../../domain/mobile/work";
import { slide } from "../../application/motion";
import {
  askChange,
  closeReview,
  dismissNotice,
  mergePr,
  openLink,
  setChange,
  toggleChangeVoice,
  useWorkStore,
} from "../../application/mobile/work";
import { useVoiceStore } from "../../application/mobile/voice";
import { Icon } from "../components/Icon";
import { useT } from "../hooks/useT";
import { Label, RoundButton, Sheet, VoiceProblem } from "./PhoneParts";

/** PR review (design: PR review): the pipeline's PR in plain words, its checks, the diff as a phone shows it (one file at
 *  a time, monospace, added and removed lines coloured), the automatic review's notes, and the two things you do with
 *  it: ask for a change (dictated or typed, it goes to the pipeline as review feedback) and approve and merge. Merging
 *  is offered only when every check is green, after a confirm sheet; anything else opens the PR on GitHub. */
export function Review({ id }: { id: string }) {
  const { t, tn } = useT();
  const pr = useWorkStore(s => s.work?.prs.find(x => x.id === id));
  const notice = useWorkStore(s => s.notice);
  const [file, setFile] = useState(0);
  const [sheet, setSheet] = useState<"change" | "merge" | null>(null);
  if (!pr)
    return (
      <div className="flex min-h-0 flex-1 flex-col">
        <Header title={t("phone.review.title")} />
        <p className="px-5 py-6 text-secondary">{t("phone.review.gone")}</p>
      </div>
    );
  const mergeable = canMerge(pr);
  const current = pr.diff[Math.min(file, pr.diff.length - 1)];
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <Header title={shortPr(pr)} />
      <div className="flex min-h-0 flex-1 flex-col gap-4.5 overflow-y-auto px-4 pt-3 pb-6">
        <div className="flex flex-col gap-1">
          <h1 className="text-xl leading-tight font-bold">{pr.title}</h1>
          <button className="text-left text-sm text-accent-text" onClick={() => openLink(pr.ticket.url)}>
            {t("phone.review.ticket", { ref: pr.ticket.ref ? `#${pr.ticket.ref} ` : "", title: pr.ticket.title })}
          </button>
        </div>
        <div className="flex flex-wrap gap-2">
          <Pill state={pr.ci} text={t(`phone.review.ci.${pr.ci}`)} />
          <Pill state={pr.security} text={t(`phone.review.security.${pr.security}`)} />
          {pr.criteria ? <Pill state="passed" text={t("phone.review.criteria")} /> : null}
          <span className="inline-flex items-center rounded-full bg-well px-2.5 py-1 text-xs">
            <span className="text-add-fg">+{pr.additions}</span>
            <span className="px-1 text-del-fg">−{pr.deletions}</span>
            <span className="text-secondary">· {tn("phone.filesChanged", pr.files)}</span>
          </span>
        </div>
        <section className="flex flex-col gap-1.5">
          <Label>{t("phone.review.what")}</Label>
          <p className="text-base leading-snug whitespace-pre-line">{pr.summary || t("phone.review.noSummary")}</p>
        </section>
        <section className="flex flex-col gap-2">
          <Label>{t("phone.review.files")}</Label>
          {pr.diff.length ? (
            <>
              <div role="tablist" className="-mx-4 flex flex-none gap-2 overflow-x-auto px-4">
                {pr.diff.map((f, i) => (
                  <button
                    key={f.path}
                    role="tab"
                    aria-selected={i === file}
                    className={`h-10 flex-none rounded-full px-3.5 text-sm font-medium ${i === file ? "bg-accent text-on-accent" : "bg-well"}`}
                    onClick={() => setFile(i)}
                  >
                    {f.path.split("/").pop()}
                  </button>
                ))}
              </div>
              <span className="text-xs break-all text-secondary">{current.path}</span>
              <Diff patch={current.patch} />
              {current.cut || pr.files > pr.diff.length ? (
                <p className="text-xs text-secondary">{t("phone.review.cut")}</p>
              ) : null}
            </>
          ) : (
            <p className="text-sm text-secondary">{t("phone.review.noDiff")}</p>
          )}
        </section>
        {pr.notes ? (
          <section className="flex flex-col gap-1.5">
            <Label>{t("phone.review.notes")}</Label>
            <p className="rounded-xl bg-well px-3.5 py-3 text-sm leading-snug whitespace-pre-line">{pr.notes}</p>
          </section>
        ) : null}
        {notice && !sheet ? (
          <p className="phone-error" onClick={dismissNotice}>
            {notice}
          </p>
        ) : null}
      </div>
      <div className="flex flex-none flex-col gap-2 border-t border-separator bg-bg px-4 pt-3 pb-[max(env(safe-area-inset-bottom),1rem)]">
        {!mergeable ? <p className="text-xs text-secondary">{t("phone.review.notGreen")}</p> : null}
        <div className="flex gap-2">
          <button
            className="h-12 flex-1 rounded-2xl border border-separator-strong font-semibold"
            onClick={() => setSheet("change")}
          >
            {t("phone.review.change")}
          </button>
          {mergeable ? (
            <button
              className="h-12 flex-1 rounded-2xl bg-accent font-semibold text-on-accent"
              onClick={() => setSheet("merge")}
            >
              {t("phone.review.merge")}
            </button>
          ) : (
            <button
              className="h-12 flex-1 rounded-2xl bg-accent font-semibold text-on-accent"
              onClick={() => openLink(pr.url)}
            >
              {t("phone.review.github")}
            </button>
          )}
        </div>
      </div>
      {sheet === "change" ? <ChangeSheet pr={pr} onClose={() => setSheet(null)} /> : null}
      {sheet === "merge" ? <MergeSheet pr={pr} onClose={() => setSheet(null)} /> : null}
    </div>
  );
}

function Header({ title }: { title: string }) {
  const { t } = useT();
  return (
    <header className="flex flex-none items-center gap-1 border-b border-separator px-2 pb-2">
      <RoundButton label={t("phone.back")} className="text-accent-text" onClick={() => slide("back", closeReview)}>
        <Icon name="left" className="glyph size-5.5 stroke-2" />
      </RoundButton>
      <span className="min-w-0 flex-1 truncate text-center text-base font-semibold">{title}</span>
      <span className="size-11 flex-none" />
    </header>
  );
}

const TONE: Record<Ci, string> = { passed: "bg-ok", running: "bg-soon", failed: "bg-bad", none: "bg-tertiary" };
function Pill({ state, text }: { state: Ci; text: string }) {
  return (
    <span className="inline-flex items-center gap-1.5 rounded-full bg-well px-2.5 py-1 text-xs text-label">
      <span className={`size-2 rounded-full ${TONE[state]}`} />
      {text}
    </span>
  );
}

/** One file's patch: a hunk header, then its lines with the new line's number, added and removed lines coloured. The
 *  lines keep their length and the block scrolls sideways, so a long line is never cut or wrapped out of place. */
function Diff({ patch }: { patch: string }) {
  const lines = parsePatch(patch);
  if (!lines.length) return null;
  return (
    <div className="-mx-4 overflow-x-auto" tabIndex={0}>
      <div className="min-w-full w-max font-mono text-xs leading-5">
        {lines.map((line, i) =>
          line.kind === "hunk" ? (
            <div key={i} className="bg-well px-4 py-0.5 text-secondary">
              {line.text}
            </div>
          ) : (
            <div
              key={i}
              className={`flex whitespace-pre ${line.kind === "add" ? "bg-add-bg" : line.kind === "del" ? "bg-del-bg" : ""}`}
            >
              <span className="w-10 flex-none pr-2 text-right text-tertiary select-none">{line.new ?? line.old}</span>
              <span
                className={`w-4 flex-none select-none ${line.kind === "add" ? "text-add-fg" : line.kind === "del" ? "text-del-fg" : ""}`}
              >
                {line.kind === "add" ? "+" : line.kind === "del" ? "−" : ""}
              </span>
              <span className="pr-4">{line.text}</span>
            </div>
          ),
        )}
      </div>
    </div>
  );
}

function ChangeSheet({ pr, onClose }: { pr: WorkPr; onClose: () => void }) {
  const { t } = useT();
  const text = useWorkStore(s => s.change);
  const busy = useWorkStore(s => !!s.busy);
  const notice = useWorkStore(s => s.notice);
  const voice = useVoiceStore(s => s.state);
  return (
    <Sheet onClose={onClose}>
      <div className="flex items-center justify-between">
        <button className="flex h-11 min-w-16 items-center text-base text-accent-text" onClick={onClose}>
          {t("phone.cancel")}
        </button>
        <h2 className="text-lg font-semibold">{t("phone.review.change")}</h2>
        <span className="min-w-16" />
      </div>
      <div className="flex flex-col gap-2 rounded-2xl border border-separator-strong p-1 focus-within:border-accent">
        <textarea
          rows={4}
          className="resize-none bg-transparent px-2.5 py-2 text-base leading-snug outline-none placeholder:text-tertiary"
          placeholder={t("phone.review.changePlaceholder")}
          aria-label={t("phone.review.changePlaceholder")}
          value={text}
          onFocus={() => voice === "listening" && toggleChangeVoice()}
          onChange={e => setChange(e.target.value)}
        />
        <button
          className="flex h-11 items-center gap-2 self-start rounded-full px-3 text-sm font-medium text-secondary"
          aria-label={t(voice === "off" ? "phone.voice" : "phone.voiceStop")}
          aria-pressed={voice !== "off"}
          disabled={voice === "finishing"}
          onClick={toggleChangeVoice}
        >
          <span
            className={`grid size-8 place-items-center rounded-full ${voice === "off" ? "bg-fill-2" : "bg-late text-on-accent"}`}
          >
            <Icon name={voice === "off" ? "mic" : "pause"} className="glyph size-4.5" />
          </span>
          {t(voice === "off" ? "phone.voice" : "phone.voiceStop")}
        </button>
      </div>
      <p className="text-sm leading-snug text-secondary">{t("phone.review.changeHelp")}</p>
      <VoiceProblem />
      {notice ? <p className="phone-error">{notice}</p> : null}
      <button
        className="inline-flex h-13 items-center justify-center gap-2 rounded-2xl bg-accent text-lg font-semibold text-on-accent disabled:opacity-40"
        disabled={busy || !text.trim()}
        onClick={async () => {
          if (await askChange(pr)) onClose();
        }}
      >
        {busy ? <span className="spinner" /> : null}
        {t("phone.review.changeSend")}
      </button>
    </Sheet>
  );
}

function MergeSheet({ pr, onClose }: { pr: WorkPr; onClose: () => void }) {
  const { t } = useT();
  const busy = useWorkStore(s => !!s.busy);
  const notice = useWorkStore(s => s.notice);
  return (
    <Sheet onClose={onClose}>
      <div className="flex flex-col gap-1 px-1">
        <h2 className="text-lg font-semibold">{t("phone.review.confirmTitle", { pr: shortPr(pr) })}</h2>
        <p className="text-sm leading-snug text-secondary">{t("phone.review.confirmHelp")}</p>
      </div>
      {notice ? <p className="phone-error">{notice}</p> : null}
      <div className="flex flex-col gap-2">
        <button
          className="inline-flex h-12 items-center justify-center gap-2 rounded-xl bg-accent font-semibold text-on-accent disabled:opacity-50"
          disabled={busy}
          onClick={async () => {
            if (await mergePr(pr)) onClose();
          }}
        >
          {busy ? <span className="spinner" /> : null}
          {t("phone.review.confirm")}
        </button>
        <button className="h-12 rounded-xl bg-well font-semibold" onClick={onClose}>
          {t("phone.cancel")}
        </button>
      </div>
    </Sheet>
  );
}

import { useState } from "react";
import type { Pending, Question } from "../../domain/conversations/types";
import { isQuestion, rulesOf } from "../../domain/conversations/rules";
import { planSteps } from "../../domain/mobile/rules";
import { answerCard, type CardDraft, keepAnswer, usePhoneStore } from "../../application/mobile/phone";
import { fileName, picturesAsked } from "../../domain/conversations/files";
import { useConversationsStore } from "../../application/conversations/store";
import { zoom } from "../../application/navigation/navigation";
import { nameOf } from "../../shared/plugins";
import { Icon } from "../components/Icon";
import { Markdown } from "../components/Markdown";
import { QuestionText } from "../components/QuestionText";
import { describe, purposeOf } from "../components/tool-change";
import { usePicture } from "../features/conversations/SentFiles";
import { useT } from "../hooks/useT";
import { useAnswerCard } from "./PhoneParts";
import { resize } from "./motion";

// it shrinks to what the screen has left (the keyboard, an error above it) and scrolls inside, so its buttons stay on it
const dock = "mx-3 mb-3 flex min-h-0 flex-col gap-3 rounded-3xl border border-separator-strong bg-raised shadow-lg";

type Fold = { folded: boolean; onFold: (folded: boolean) => void };

/** The card of the open conversation, docked under it: a permission, or a plan to approve or a question, which fold
 *  (`foldable`). */
export function DockedCard({ request, ...fold }: { request: Pending } & Fold) {
  return isQuestion(request) ? (
    <QuestionCard request={request} {...fold} />
  ) : request.tool_name === "ExitPlanMode" && typeof request.input.plan === "string" ? (
    <PlanCard request={request} plan={request.input.plan} {...fold} />
  ) : (
    <PermissionCard request={request} />
  );
}

/** A tall card's title: a tap folds the card to a bar, to read the conversation behind it, and back. `line` shows under
 *  the title while it is folded. */
function FoldTitle(props: { title: string; line?: string } & Fold) {
  const { title, line, folded, onFold } = props;
  return (
    <button
      className="-my-2 flex min-h-11 min-w-0 flex-1 items-center gap-2 text-left"
      aria-expanded={!folded}
      onClick={e => resize(e.currentTarget.closest<HTMLElement>("[data-card]"), () => onFold(!folded))}
    >
      <Icon
        name="chevron"
        className={`glyph size-4 flex-none stroke-2 text-accent-text transition-transform ${folded ? "rotate-180" : ""}`}
      />
      <span className="flex min-w-0 flex-col">
        <span className="text-xs font-semibold tracking-wide text-accent-text uppercase">{title}</span>
        {folded && line ? <span className="truncate text-base font-medium">{line}</span> : null}
      </span>
    </button>
  );
}

/** The agent asks to leave plan mode: its plan as a numbered list (as a document when it has no list), Change… to send it
 *  back (the agent stays in plan mode, the reply goes in the composer), Approve plan to let it start. Its title folds it. */
function PlanCard({ request, plan, folded, onFold }: { request: Pending; plan: string } & Fold) {
  const { t } = useT();
  const { busy, err, pick } = useAnswerCard(request);
  const steps = planSteps(plan);
  return (
    <div data-card className={`${dock} max-h-3/4 p-3.5`}>
      <div role="alert" className="flex flex-none">
        <FoldTitle title={t("phone.planTitle", { agent: nameOf(request.provider) })} folded={folded} onFold={onFold} />
      </div>
      <div className={`${folded ? "hidden" : ""} min-h-0 flex-1 overflow-y-auto`}>
        {steps.length ? (
          <ol className="flex flex-col gap-2.5">
            {steps.map((step, i) => (
              <li key={i} className="flex items-start gap-3 text-base leading-snug">
                <span className="grid size-6 flex-none place-items-center rounded-full bg-fill-2 text-sm font-semibold text-secondary">
                  {i + 1}
                </span>
                <span className="min-w-0 wrap-anywhere">{step}</span>
              </li>
            ))}
          </ol>
        ) : (
          <Markdown className="md-note" text={plan} />
        )}
      </div>
      {err ? <p className="phone-error flex-none">{err}</p> : null}
      <div className={`${folded ? "hidden" : "flex"} flex-none gap-2`}>
        <button
          className="h-12 flex-1 rounded-xl border border-separator-strong bg-bg text-base font-semibold disabled:opacity-50"
          disabled={busy}
          onClick={() => pick("deny")}
        >
          {t("phone.planChange")}
        </button>
        <button
          className="h-12 flex-1 rounded-xl bg-accent text-base font-semibold text-on-accent disabled:opacity-50"
          disabled={busy}
          onClick={() => pick("allow")}
        >
          {t("phone.planApprove")}
        </button>
      </div>
    </div>
  );
}

function PermissionCard({ request }: { request: Pending }) {
  const { t } = useT();
  const { busy, err, pick } = useAnswerCard(request);
  const bash = request.tool_name === "Bash";
  const purpose = purposeOf(request);
  return (
    <div className={`${dock} p-3.5`}>
      <div role="alert" className="flex flex-none flex-col gap-1">
        <span className="text-sm font-semibold text-label">
          {bash
            ? t("phone.wantsToRun", { agent: nameOf(request.provider) })
            : t("phone.wantsToUse", { agent: nameOf(request.provider), tool: request.tool_name })}
        </span>
        {purpose ? <p className="max-h-24 overflow-y-auto text-base leading-snug wrap-anywhere">{purpose}</p> : null}
      </div>
      <div className="max-h-48 min-h-0 overflow-y-auto rounded-xl bg-well px-3 py-2.5 font-mono text-sm leading-snug whitespace-pre-wrap wrap-anywhere">
        {describe(request)}
      </div>
      {err ? <p className="phone-error flex-none">{err}</p> : null}
      <div className="flex flex-none gap-2">
        <button
          className="h-12 flex-1 rounded-xl border border-separator-strong bg-bg text-base font-semibold disabled:opacity-50"
          disabled={busy}
          onClick={() => pick("deny")}
        >
          {t("phone.deny")}
        </button>
        <button
          className="h-12 flex-1 rounded-xl bg-accent text-base font-semibold text-on-accent disabled:opacity-50"
          disabled={busy}
          onClick={() => pick("allow")}
        >
          {t("phone.allowButton")}
        </button>
      </div>
      {request.suggestions?.length ? (
        <button
          className="h-11 flex-none text-base font-medium text-accent-text"
          disabled={busy}
          onClick={() => pick("always")}
        >
          {t("phone.alwaysAllow")}
          <span className="block truncate font-mono text-xs font-normal text-secondary">
            {rulesOf(request).join(", ")}
          </span>
        </button>
      ) : null}
    </div>
  );
}

/** The pictures a question is about, on the card itself: a tap shows one large. */
function AskedPictures({ chat }: { chat: string }) {
  const items = useConversationsStore(s => s.messages[chat]);
  const { paths, urls } = picturesAsked(items);
  if (!paths.length && !urls.length) return null;
  return (
    <div className="-mx-4 flex flex-none gap-2 overflow-x-auto px-4 py-0.5">
      {paths.map(path => (
        <SentPicture key={path} path={path} chat={chat} />
      ))}
      {urls.map(url => (
        <Picture key={url} url={url} name="" />
      ))}
    </div>
  );
}

function SentPicture({ path, chat }: { path: string; chat: string }) {
  return <Picture url={usePicture(path, chat)} name={fileName(path)} />;
}

// its name stands in while it loads, or when it cannot be read
function Picture({ url, name }: { url: string | null; name: string }) {
  const { t } = useT();
  return url ? (
    <button
      className="flex-none"
      aria-label={[t("img.open"), name].filter(Boolean).join(" ")}
      onClick={() => zoom(url)}
    >
      <img className="block h-28 max-w-56 rounded-xl bg-well object-cover ring-1 ring-separator" src={url} alt="" />
    </button>
  ) : (
    <span className="grid h-28 w-36 flex-none place-items-center rounded-xl bg-well p-2 text-xs wrap-anywhere text-secondary">
      {name}
    </span>
  );
}

const OTHER = "\u0000other";
const UNANSWERED: CardDraft = { at: 0, picked: {}, other: {} };

/** AskUserQuestion on a phone: one question at a time, its options as 56px rows with a radio (a check when several
 *  may be picked), "Other…" to type an answer, Next until the last question, then Submit. Its title folds the card to a
 *  bar, to read the conversation and open its pictures before answering; what was picked stays. */
function QuestionCard({ request, folded, onFold }: { request: Pending } & Fold) {
  const { t } = useT();
  const questions: Question[] = request.input.questions ?? [];
  // in the store: leaving the conversation to look something up keeps the answer so far
  const draft = usePhoneStore(s => s.answers[request.id] ?? UNANSWERED);
  const { at, picked, other } = draft;
  const keep = (next: Partial<CardDraft>) => keepAnswer(request.id, { ...draft, ...next });
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const question = questions[at];
  if (!question) return null;
  const chosen = picked[at] ?? [];
  const typing = chosen.includes(OTHER);
  const ready = chosen.some(c => c !== OTHER) || (typing && !!other[at]?.trim());
  const last = at === questions.length - 1;
  const toggle = (option: string) => {
    const next = question.multiSelect
      ? chosen.includes(option)
        ? chosen.filter(c => c !== option)
        : [...chosen, option]
      : [option];
    keep({ picked: { ...picked, [at]: next } });
  };
  const decide = async (choice: "deny" | "submit") => {
    setBusy(true);
    // built outside the try: the React compiler can't handle conditionals inside one
    const reply =
      choice === "deny"
        ? ("deny" as const)
        : {
            picked: questions.map((_, qi) => (picked[qi] ?? []).filter(c => c !== OTHER)),
            other: questions.map((_, qi) => ((picked[qi] ?? []).includes(OTHER) ? (other[qi] ?? "") : "")),
            notes: questions.map(() => ""),
          };
    try {
      await answerCard(request, reply);
      keepAnswer(request.id, null);
      setErr("");
    } catch (e) {
      setErr(String(e));
    }
    setBusy(false);
  };
  const row = (selected: boolean) =>
    `flex min-h-14 flex-none items-center gap-3 rounded-2xl px-3.5 py-2 ${selected ? "border-2 border-accent bg-accent-soft" : "border border-separator-strong"}`;
  const kind = question.multiSelect ? "checkbox" : "radio";
  return (
    <div data-card className={`${dock} max-h-3/4 p-4`}>
      <div className="flex flex-none items-center justify-between gap-2">
        <FoldTitle
          title={
            questions.length > 1
              ? t("phone.agentAsks", { agent: nameOf(request.provider), n: at + 1, total: questions.length })
              : t("phone.agentAsksOne", { agent: nameOf(request.provider) })
          }
          line={question.question}
          folded={folded}
          onFold={onFold}
        />
        <button
          className="-my-2 -mr-2 h-11 px-2 text-sm font-medium text-secondary"
          disabled={busy}
          onClick={() => decide("deny")}
        >
          {t("card.skip")}
        </button>
      </div>
      {/* a long question scrolls with its options, so they and Submit stay on the card */}
      <div className={`${folded ? "hidden" : "flex"} min-h-0 flex-1 flex-col gap-3 overflow-y-auto`}>
        <div role="alert">
          <QuestionText
            className={question.question.trim().includes("\n") ? "" : "text-lg!"}
            text={question.question}
          />
        </div>
        <AskedPictures chat={request.project} />
        {err ? <p className="phone-error">{err}</p> : null}
        <div
          role={question.multiSelect ? "group" : "radiogroup"}
          aria-label={question.question}
          className="flex flex-col gap-2"
        >
          {(question.options ?? []).map(option => (
            <label key={option.label} className={row(chosen.includes(option.label))}>
              <input
                type={kind}
                name={`q${at}`}
                className="size-5 flex-none accent-accent"
                checked={chosen.includes(option.label)}
                disabled={busy}
                onChange={() => toggle(option.label)}
              />
              <span className="flex min-w-0 flex-col gap-0.5">
                <span className="text-base font-medium">{option.label}</span>
                {option.description ? <span className="text-xs text-secondary">{option.description}</span> : null}
              </span>
            </label>
          ))}
          <label className={row(typing)}>
            <input
              type={kind}
              name={`q${at}`}
              className="size-5 flex-none accent-accent"
              checked={typing}
              disabled={busy}
              onChange={() => toggle(OTHER)}
            />
            {typing ? (
              <input
                autoFocus
                className="h-10 min-w-0 flex-1 bg-transparent text-base outline-none placeholder:text-tertiary"
                placeholder={t("card.other")}
                value={other[at] ?? ""}
                onChange={e => keep({ other: { ...other, [at]: e.target.value } })}
              />
            ) : (
              <span className="text-base font-medium">{t("card.other")}</span>
            )}
          </label>
        </div>
      </div>
      <button
        className={`${folded ? "hidden" : ""} h-12 flex-none rounded-2xl bg-accent text-lg font-semibold text-on-accent disabled:opacity-40`}
        disabled={busy || !ready}
        onClick={() => (last ? decide("submit") : keep({ at: at + 1 }))}
      >
        {t(last ? "phone.submit" : "phone.next")}
      </button>
    </div>
  );
}

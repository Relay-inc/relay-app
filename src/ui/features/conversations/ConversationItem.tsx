import { memo } from "react";
import type { Item } from "../../../domain/conversations/types";
import { esc } from "../../../shared/html";
import { sentAt } from "../../../shared/format";
import { usd } from "../../../application/usage/usage";
import { raw } from "../../../shared/i18n";
import { isRelayTurn, reportKey, slackTurn } from "../../../domain/orchestrator/rules";
import { useT } from "../../hooks/useT";
import { Html } from "../../components/Html";
import { Icon } from "../../components/Icon";
import { useFresh } from "../../hooks/useEnding";
import { UserMessage } from "./UserMessage";
import { Answer } from "./Answer";
import { Thinking } from "./Thinking";
import { ToolStep } from "./ToolStep";
import { SentFiles } from "./SentFiles";
import { ArtifactCard } from "../artifacts/ArtifactCard";
import { NoteLine } from "./NoteLine";
import { LoginCard } from "./LoginCard";
import { RelayTurn } from "./RelayTurn";
import { ReportCard } from "../orchestrator/ReportCard";

const FROM = { slack: "slack.from", github: "slack.fromGithub", linear: "slack.fromLinear" } as const;

/** One line of the conversation. Memoised on the item: Immer keeps untouched items identical, so a stream delta
 *  redraws only the item it changed (the compiler does not skip a list child whose props did not change). */
export const ConversationItem = memo(function ConversationItem({ item }: { item: Item }) {
  const { t } = useT();
  switch (item.kind) {
    case "me":
      // a worker's report into the coordinator shows as that worker, a Slack message as its asker's
      if (isRelayTurn(item.text)) {
        const slack = slackTurn(item.text);
        if (slack) return <RelayTurn text={slack.text} label={t(FROM[slack.source], { name: slack.name })} />;
        return reportKey(item.text) ? <ReportCard item={item} /> : <RelayTurn text={item.text} />;
      }
      return <UserMessage text={item.text} imgs={item.imgs} files={item.files} at={item.at} />;
    case "agent":
      return <RelayTurn text={item.text} label={t("conv.fromAgent", { from: item.from || "?" })} />;
    case "ai":
      return <Answer text={item.text} />;
    case "thinking":
      return <Thinking text={item.text} />;
    case "tool":
      if (item.sent) return <SentFiles files={item.sent.files} caption={item.sent.caption} />;
      return item.artifact ? <ArtifactCard artifact={item.artifact} /> : <ToolStep item={item} />;
    case "allowed":
    case "denied":
      return <AnsweredLine item={item} />;
    case "err":
      return item.login ? <LoginCard /> : <div className="err-box">{item.text}</div>;
    case "done":
      return <DoneLine item={item} />;
    case "compact":
      // like the end of a turn, a label between two lines; it pulses while the summary is written
      return (
        <div className="flex items-center gap-2.5 text-tertiary text-xs">
          <span className="flex-1 h-px bg-separator"></span>
          <span className={item.state === "run" ? "animate-pulse" : ""}>{item.text}</span>
          <span className="flex-1 h-px bg-separator"></span>
        </div>
      );
    default:
      return <NoteLine text={item.text} />;
  }
});

// what a turn did, the counts that are not zero; a cost under half a cent rounds to $0.00 and says nothing
/** What was answered on a permission card, where the card stood. Just answered, the line rises into the card's place
 *  and its mark draws in (ui/styles/delight.css). */
function AnsweredLine({ item }: { item: Item }) {
  const { th } = useT();
  const fresh = useFresh(item.at);
  const ok = item.kind === "allowed";
  return (
    <div
      className={`flex items-center gap-2 text-[13px] text-secondary -my-1 [&_code]:font-mono [&_code]:text-xs [&_code]:bg-fill-2 [&_code]:text-label [&_code]:px-1.25 [&_code]:py-px [&_code]:rounded-sm [&_code]:truncate ${fresh ? "dl-rise" : ""}`}
    >
      <Icon
        name={ok ? "check" : "close"}
        className={`glyph size-3.5 flex-none stroke-2 ${ok ? "text-ok" : "text-late"} ${fresh ? "dl-wipe" : ""}`}
      />
      {/* the text and the command are flex items, as in the line itself, so a long command truncates */}
      <Html
        className="flex items-center gap-2 min-w-0"
        html={th(ok ? "card.allowed" : "card.denied", { c: raw(`<code>${esc(item.text)}</code>`) })}
      />
    </div>
  );
}

/** The end of a turn: a centred label between two lines under the answer, so it is clear the agent stopped. A turn
 *  that just ended lets it rise in, on the phone with a check that draws in. */
function DoneLine({ item }: { item: Item }) {
  const { tn, locale } = useT();
  const fresh = useFresh(item.at);
  return (
    <div className={`flex items-center gap-2.5 text-tertiary text-xs ${fresh ? "dl-rise" : ""}`}>
      <span className="flex-1 h-px bg-separator"></span>
      {fresh ? (
        <Icon
          name="check"
          className="dl-wipe glyph -mr-1.5 hidden size-3.5 flex-none stroke-2 text-ok in-data-phone:block"
        />
      ) : null}
      {[
        item.text,
        item.at ? sentAt(item.at, locale) : "",
        ...(item.receipt ? receiptParts(item.receipt, tn, locale) : []),
      ]
        .filter(Boolean)
        .join(" · ")}
      <span className="flex-1 h-px bg-separator"></span>
    </div>
  );
}

function receiptParts(r: NonNullable<Item["receipt"]>, tn: ReturnType<typeof useT>["tn"], locale: string) {
  return [
    r.edits ? tn("work.edits", r.edits) : "",
    r.errors ? tn("work.errors", r.errors) : "",
    r.agents ? tn("work.agents", r.agents) : "",
    r.cost && r.cost >= 0.005 ? usd(r.cost, locale) : "",
  ];
}

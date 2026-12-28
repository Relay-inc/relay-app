import { useEffect, useState } from "react";
import type { Item } from "../../../domain/conversations/types";
import { agent } from "../../../shared/plugins";
import { useConversationsStore } from "../../../application/conversations/store";
import { useNavigationStore } from "../../../application/navigation/store";
import { chatBar } from "../../../application/conversations/selectors";
import { answerAsk, routeTo } from "../../../application/conversations/actions";
import { chatAgent } from "../../../application/agents/agents";
import { project, projectName as shownProject } from "../../../application/workspace/vault";
import { useDerived } from "../../hooks/useDerived";
import { useT } from "../../hooks/useT";
import { ConversationItem } from "./ConversationItem";
import { ContinuedLink } from "./ContinuedLink";
import { NoteLine } from "./NoteLine";
import { LoadedHistory } from "./LoadedHistory";
import { ProjectHome } from "./ProjectHome";
import { PendingRequest } from "./PendingRequest";
import { RouteChoice } from "./RouteChoice";
import { UserMessage } from "./UserMessage";
import { ToolGroup } from "./ToolGroup";
import { Working } from "./Working";

// the tool calls between two messages fold into one group, keyed by the index of its first step; a published
// Artifact and the files Claude sent are cards of its own between them, never folded away
export function groupSteps(items: Item[]) {
  const out: { at: number; item: Item; steps?: Item[] }[] = [];
  items.forEach((item, at) => {
    const last = out[out.length - 1];
    if (item.kind !== "tool" || item.artifact || item.sent) out.push({ at, item });
    else if (last?.steps) last.steps.push(item);
    else out.push({ at, item, steps: [item] });
  });
  return out;
}

/** The open conversation: what was said and done, a question about the project, the cards waiting, the working
 *  indicator and the messages the agent has not read yet. A stream delta changes one item; the others keep their identity and do not redraw.
 *  `cards`: false where the container shows the cards itself (the phone docks them under the conversation); `empty`:
 *  the line of a conversation with nothing in it yet, where the desktop's (about projects) does not fit. */
export function ConversationView({ cards = true, empty }: { cards?: boolean; empty?: string }) {
  const { t } = useT();
  const selected = useNavigationStore(s => s.selected);
  const items = useConversationsStore(s => s.messages[selected]);
  const busy = useConversationsStore(s => s.status[selected] === "busy");
  const outside = useConversationsStore(s => selected in s.outside);
  // the phrase of what Claude does now, from Claude Code's classifier
  const line = useConversationsStore(s => s.taskLine[selected]);
  // when the agent last sent anything: a turn followed outside the app by its transcript's last line
  const heard = useConversationsStore(s => (selected in s.outside ? s.outsideAt[selected]?.to : s.heardAt[selected]));
  // the machine the conversation runs on, by name, while it does not answer: its turn's events wait until it does
  const offline = useConversationsStore(s => {
    const id = s.machines[selected]?.id;
    const machine = id ? s.machineList.find(m => m.id === id) : undefined;
    return machine && !machine.online ? machine.name : null;
  });
  // that machine answering again while this conversation shows: said for a moment instead of silently going on
  const [seen, setSeen] = useState({ selected, offline });
  const [back, setBack] = useState<string | null>(null);
  if (seen.selected !== selected || seen.offline !== offline) {
    setSeen({ selected, offline });
    setBack(seen.selected === selected && !offline ? seen.offline : null);
  }
  useEffect(() => {
    if (!back) return;
    const timer = window.setTimeout(() => setBack(null), 4000);
    return () => clearTimeout(timer);
  }, [back]);
  const pendingList = useConversationsStore(s => s.pendingList);
  const unread = useConversationsStore(s => s.waiting[selected]);
  const loading = useConversationsStore(s => s.loading.has(selected));
  const routeHits = useConversationsStore(s => (s.routeChoice?.key === selected ? s.routeChoice.hits : null));
  const askHits = useConversationsStore(s => s.chats[selected]?.ask);
  // the project it is under (for the empty line), whether a terminal session is writing, and the agent's name
  const where = useDerived(() => {
    const { session, projectName, coordinator } = chatBar(selected);
    const id = chatAgent(selected);
    return {
      name: project(projectName) ? shownProject(projectName) : null,
      home: !session && !coordinator && project(projectName) ? projectName : null, // a vault project's own conversation
      coordinator,
      writing: !!session?.busy,
      agent: agent(id)?.name ?? id,
    };
  });
  const waiting = pendingList.filter(request => request.project === selected);
  const working = t("work.working", { agent: where.agent });
  // ponytail: a transcript has no turn ends, so a turn Claude starts itself after a reload counts from the last message
  // a tool still running may be quiet for long (a build, a test run, a subagent)
  const toolRunning = busy && [...(items || [])].reverse().find(item => item.kind === "tool")?.state === "run";
  return (
    <div className="flex flex-col gap-5">
      <ContinuedLink of={selected} side="from" />
      <LoadedHistory key={selected} loading={loading && !items?.length}>
        {/* the rest is append-only, so an index is stable; a tool line keeps its call id */}
        {items?.length ? (
          groupSteps(items).map(entry =>
            entry.steps ? (
              <ToolGroup key={entry.at} steps={entry.steps} />
            ) : (
              <ConversationItem key={entry.item.id ?? entry.at} item={entry.item} />
            ),
          )
        ) : where.home && empty === undefined && !busy && !unread?.length ? (
          <ProjectHome name={where.home} />
        ) : (
          <NoteLine
            text={
              empty ??
              (where.coordinator
                ? t("chat.emptyOrch")
                : where.name
                  ? t("chat.emptyProject", { name: where.name })
                  : t("chat.emptyGeneral"))
            }
          />
        )}
      </LoadedHistory>
      <ContinuedLink of={selected} side="next" />
      {routeHits ? <RouteChoice hits={routeHits} onRoute={routeTo} /> : null}
      {askHits ? <RouteChoice hits={askHits} onRoute={answerAsk} /> : null}
      {cards ? waiting.map(request => <PendingRequest key={request.id} request={request} />) : null}
      {/* the composer's working line says it runs and since when; this one only for what that line doesn't say.
          Permission cards take its place while waiting */}
      {busy && !waiting.length && (offline || back || outside || line) ? (
        <Working
          label={working}
          text={
            offline
              ? t("work.machineOffline", { machine: offline })
              : back
                ? t("work.machineBack", { machine: back })
                : outside
                  ? t("work.outside")
                  : (line ?? working)
          }
          heard={toolRunning ? undefined : heard}
          alert={!!offline}
        />
      ) : null}
      {where.writing ? <Working text={t("term.writing")} /> : null}
      {/* sent, not read by the agent yet: it moves up into the conversation where the agent takes it up */}
      {unread?.length ? (
        <div className="flex flex-col gap-5 opacity-55">
          {unread.map((item, i) => (
            <UserMessage key={i} text={item.text} imgs={item.imgs} files={item.files} at={item.at} />
          ))}
          <div className="self-end -mt-3.5 text-xs text-tertiary">{t("work.waiting", { agent: where.agent })}</div>
        </div>
      ) : null}
    </div>
  );
}

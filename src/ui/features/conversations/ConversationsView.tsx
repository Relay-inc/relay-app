import { useRef } from "react";
import {
  isView,
  pageOf,
  pluginIdOf,
  COLLECTION_VIEW,
  GRAPH,
  INBOX_VIEW,
  MAIL,
  PRS,
  REM,
  ARCHIVE,
  AUTO,
  PIPES,
  USAGE,
  WAIT,
  reviewOf,
  meetingOf,
} from "../../../domain/navigation/views";
import { boardOf } from "../../../application/navigation/navigation";
import { useConversationsStore } from "../../../application/conversations/store";
import { useNavigationStore } from "../../../application/navigation/store";
import { chatBar } from "../../../application/conversations/selectors";
import { openTerminal, rename, togglePhoneShare, toggleRemote } from "../../../application/conversations/actions";
import { closeTool, openProjectPanel, select, logScrolled, backTop } from "../../../application/navigation/navigation";
import { showInGraph } from "../../../application/navigation/graph";
import { useDerived } from "../../hooks/useDerived";
import { useUiRequest } from "../../hooks/useUiRequest";
import { useStickToBottom } from "../../hooks/useStickToBottom";
import { SelectedView } from "../../app/SelectedView";
import { PullRequestsView } from "../pull-requests/PullRequestsView";
import { GraphView } from "../workspace/GraphView";
import { InboxView } from "../inbox/InboxView";
import { CollectionView } from "../collections/CollectionView";
import { MailView } from "../mail/MailView";
import { TodayView } from "../today/TodayView";
import { ReviewView } from "../today/ReviewView";
import { MeetingView } from "../meeting/MeetingView";
import { PluginView } from "../plugins/PluginView";
import { PageView } from "../workspace/PageView";
import { PageBroken } from "../workspace/PageBroken";
import { ErrorBoundary } from "../../components/ErrorBoundary";
import { ChatBar } from "./ChatBar";
import { ProjectPanel } from "./ProjectPanel";
import { BackgroundTasks } from "./BackgroundTasks";
import { Subagents } from "./Subagents";
import { Todos } from "./Todos";
import { MoveBar } from "./MoveBar";
import { RetryBar } from "./RetryBar";
import { RepoBar } from "./RepoBar";
import { RepoWorkBar } from "./RepoWorkBar";
import { BgTasksBar } from "./BgTasksBar";
import { SlackBar } from "./SlackBar";
import { BtwCard } from "./BtwCard";
import { Composer } from "./Composer";
import { NewReminder } from "./NewReminder";
import { UsageReload } from "../usage/UsageReload";
import { TodayReload } from "../today/TodayReload";
import { PrsReload } from "./PrsReload";
import { Toast } from "./Toast";
import { MailReload } from "../mail/MailReload";
import { ORCH, pipeKey } from "../../../domain/orchestrator/rules";
import { workerRuns } from "../../../application/orchestrator/orchestrator";
import { WorkerDetail } from "../orchestrator/WorkerDetail";
import { OrchestratorEmpty } from "../orchestrator/OrchestratorEmpty";
import { OrchestratorBack } from "../orchestrator/OrchestratorBack";
import { AgentsToggle } from "../agents/AgentsToggle";
import { FilesToggle } from "./FilesList";
import { StartOver } from "../../components/StartOver";
import { resetOrchestrator } from "../../../application/orchestrator/orchestrator";
import { PipeStrip } from "../pipeline/PipeStrip";
import { PipeCards } from "../pipeline/PipeCards";
import { AgentPage } from "../agents/AgentPage";
import { AgentBack } from "../agents/AgentBack";
import { chatWidth, column } from "./layout";
import { useT } from "../../hooks/useT";
import { ToLatest, ToStart } from "./ScrollArrows";
import { FindBar } from "./FindBar";

// the log follows its end in conversations, not in the views
const onConversation = () => !isView(useNavigationStore.getState().selected);

/** The centre column: the title bar, the open conversation or view, the agents it spawned, the composer. */
export function ConversationsView({ className }: { className: string }) {
  const { t } = useT();
  const selected = useNavigationStore(s => s.selected);
  const projectPanel = useNavigationStore(s => s.projectPanel);
  const toast = useNavigationStore(s => s.toast);
  const busy = useConversationsStore(s => s.status[selected] === "busy");
  // answered no, or a Cmd-K offer still waiting in the conversation
  const dismissed = useConversationsStore(s => s.dismissed.has(selected) || !!s.chats[selected]?.ask);
  const onView = isView(selected);
  const board = boardOf(selected);
  const hasSubagents = useConversationsStore(s => !onView && !!s.subs[selected]?.length);
  const bar = useDerived(() => chatBar(selected));
  // a worker shown as its page next to the orchestrator's column, and the orchestrator before its first task
  const workerPage = useNavigationStore(s => s.orchDetail);
  // a subagent Claude Code spawned here, shown as its page next to the agents column
  const agentPage = useNavigationStore(s => s.agentPage);
  // the workers the column lists: a closed worker stays in the store but no longer counts
  const noWorkers = useDerived(() => {
    const { run, earlier } = workerRuns();
    return !run.length && !earlier.length;
  });
  const orchNew = useConversationsStore(s => selected === ORCH && !s.messages[ORCH]?.length);
  const orchEmpty = orchNew && noWorkers;
  const orchHint = selected === ORCH ? "orch.hint.coord" : workerPage ? "orch.hint.worker" : null;

  // stay at the bottom while it grows: true when the log was within 80 px of the bottom. Followed on every resize of
  // the content and of the log itself (a toast, the agents or a taller composer take its height), in conversations only
  const log = useRef<HTMLDivElement>(null);
  const msgs = useRef<HTMLDivElement>(null);
  // the Pull requests and Mail views scroll their list and the open item apart, so they fill the pane instead of the log
  const review = reviewOf(selected);
  // a meeting: its own header and steps, each scrolling itself
  const meeting = meetingOf(selected);
  // a plugin's view is a page of its own in a frame, which scrolls itself
  const plugin = pluginIdOf(selected);
  // a workspace's note as a page: its own bar and scroll (with Experimental › Files off too)
  const page = pageOf(selected);
  const ownScroll =
    !!page ||
    selected === PRS ||
    selected === MAIL ||
    selected === GRAPH ||
    selected === INBOX_VIEW ||
    selected === COLLECTION_VIEW ||
    selected === WAIT ||
    !!review ||
    !!meeting ||
    plugin !== undefined;
  const { stickRef, onScroll: followScroll } = useStickToBottom(log, msgs, !ownScroll, onConversation);
  const onScroll = () => {
    followScroll();
    const el = log.current!;
    if (!onView) logScrolled(selected, stickRef.current ? null : el.scrollTop); // for Back from a page opened here
  };
  // Back from a page: the log where it was when the page opened
  useUiRequest("scroll-back", () => {
    const top = backTop();
    if (top === null) return;
    stickRef.current = false;
    requestAnimationFrame(() => log.current && (log.current.scrollTop = top));
  });
  useUiRequest("scroll-top", () => {
    stickRef.current = false;
    requestAnimationFrame(() => log.current && (log.current.scrollTop = 0));
  });

  // the pipeline's strip and its cards: a row or the bar's Needs you scrolls the log to that card and lights it
  const jumpToNeed = (id: string) => {
    const card = document.getElementById(`pipe-need-${id}`);
    if (!card) return;
    stickRef.current = false;
    card.scrollIntoView({ block: "center", behavior: "smooth" });
    card.classList.remove("need-ring");
    void card.offsetWidth; // restarts the animation when it is jumped to again
    card.classList.add("need-ring");
    card.addEventListener("animationend", () => card.classList.remove("need-ring"), { once: true });
  };
  const asked = onView || !!bar.session || !!bar.projectName || bar.coordinator || dismissed || busy;
  const chatBarEl = (
    <ChatBar
      key={selected}
      heading={bar.heading}
      img={bar.img}
      tint={bar.tint}
      icon={bar.icon}
      editable={!onView && !bar.coordinator}
      sub={bar.sub}
      value={bar.title}
      readonly={!!bar.session}
      renamable={bar.renamable}
      noTerm={bar.noTerm}
      locked={bar.locked}
      remote={bar.remote}
      phoneShared={bar.phoneShared}
      tools={bar.tools}
      back={!!bar.tools?.back}
      actions={
        selected === REM ? (
          <NewReminder />
        ) : selected === PRS ? (
          <PrsReload />
        ) : selected === USAGE ? (
          <UsageReload />
        ) : selected === WAIT ? (
          <TodayReload />
        ) : selected === MAIL ? (
          <MailReload />
        ) : bar.pipe ? null : bar.coordinator ? (
          orchNew ? null : (
            <StartOver help={t("orch.resetHelp")} onConfirm={() => void resetOrchestrator()} />
          )
        ) : (
          <>
            <FilesToggle />
            {hasSubagents ? <AgentsToggle /> : null}
          </>
        )
      }
      onEditProject={bar.tools?.back ? closeTool : openProjectPanel}
      onRename={rename}
      onOpenTerminal={openTerminal}
      onStopRemote={() => toggleRemote(selected)}
      onStopPhoneShare={() => togglePhoneShare(selected)}
      // the pipeline's conversation, where the user follows it
      onOpenPipeline={() => bar.tools && select(pipeKey(bar.tools.project))}
      onShowInGraph={bar.renamable && !bar.session ? () => showInGraph(selected) : undefined}
    />
  );
  // a meeting brings its own title bar (back to Today, the recording's controls)
  if (meeting) return <MeetingView className={`${className} relative bg-bg`} />;
  if (page) {
    const place = `${className} relative bg-bg`;
    return (
      <ErrorBoundary key={page} fallback={error => <PageBroken target={page} error={error} className={place} />}>
        <PageView target={page} className={place} />
      </ErrorBoundary>
    );
  }
  if (ownScroll)
    return (
      <div className={`${className} flex flex-col relative bg-bg`}>
        {chatBarEl}
        {selected === PRS ? (
          <PullRequestsView className="flex-1" />
        ) : selected === GRAPH ? (
          <GraphView className="flex-1" />
        ) : selected === INBOX_VIEW ? (
          <InboxView className="flex-1" />
        ) : selected === COLLECTION_VIEW ? (
          <CollectionView className="flex-1" />
        ) : selected === WAIT ? (
          <TodayView className="flex-1" />
        ) : review ? (
          <ReviewView className="flex-1" />
        ) : plugin !== undefined ? (
          <PluginView key={plugin} id={plugin} className="flex-1" />
        ) : (
          <MailView className="flex-1" />
        )}
      </div>
    );
  return (
    <div className={`${className} flex flex-col relative bg-bg`}>
      {agentPage ? <AgentBack /> : workerPage ? <OrchestratorBack /> : chatBarEl}
      {projectPanel ? <ProjectPanel /> : null}
      {bar.pipe ? <PipeStrip project={bar.pipe} onJump={jumpToNeed} /> : null}
      {onView ? null : (
        <FindBar
          className={`${column} mt-2`}
          log={log}
          msgs={msgs}
          onJump={() => {
            stickRef.current = false;
          }}
        />
      )}
      <div
        id="log"
        ref={log}
        className={`flex-1 overflow-y-auto pb-3 ${selected === REM ? "pt-6" : "pt-7"}`}
        onScroll={onScroll}
      >
        {onView ? null : (
          <ToStart
            log={log}
            selected={selected}
            go={() => {
              stickRef.current = false;
              log.current?.scrollTo({ top: 0, behavior: "smooth" });
            }}
          />
        )}
        <div
          ref={msgs}
          id="msgs"
          className={`mx-auto flex flex-col gap-5 ${board ? "px-5" : selected === REM || selected === ARCHIVE ? "max-w-180 px-8" : selected === USAGE || selected === AUTO || selected === PIPES ? "w-full max-w-245 px-7" : `w-full ${chatWidth} px-8`}`}
        >
          {agentPage ? (
            <AgentPage key={agentPage} id={agentPage} />
          ) : workerPage ? (
            <WorkerDetail workerKey={selected} />
          ) : orchEmpty ? (
            <OrchestratorEmpty />
          ) : (
            <SelectedView />
          )}
          {bar.pipe ? <PipeCards project={bar.pipe} /> : null}
          {/* on Reminders the chip sticks to the bottom of the scroller */}
          {toast && selected === REM ? (
            <div className="sticky bottom-3 pt-2 pb-1">
              <Toast toast={toast} />
            </div>
          ) : null}
        </div>
        {onView ? null : (
          <ToLatest
            log={log}
            selected={selected}
            following={() => stickRef.current}
            go={() => {
              stickRef.current = true;
              log.current?.scrollTo({ top: log.current.scrollHeight, behavior: "smooth" });
            }}
          />
        )}
      </div>
      {hasSubagents && !workerPage && !agentPage ? <Subagents className={`${column} mb-1.5`} /> : null}
      {onView || workerPage || agentPage ? null : <BackgroundTasks className={`${column} mb-1.5`} />}
      {onView || workerPage || agentPage ? null : <Todos className={`${column} mb-1.5`} />}
      {toast && selected !== REM ? (
        <div className={`${column} mb-2`}>
          <Toast toast={toast} />
        </div>
      ) : null}
      <RepoBar className={column} />
      <RepoWorkBar className={column} />
      <BgTasksBar className={column} />
      <RetryBar className={column} />
      {onView || agentPage || workerPage ? null : <SlackBar className={`${column} mt-2`} />}
      <MoveBar className={column} session={bar.session} asked={asked} />
      {onView || agentPage ? null : <BtwCard className={column} />}
      {onView || agentPage ? null : <Composer className={`${column} mt-2 ${orchHint ? "mb-1.5" : "mb-4.5"}`} />}
      {/* who the composer talks to in the orchestrator: the coordinator, or the open worker */}
      {orchHint ? <span className={`${column} mb-4 pl-9 text-[11px] text-tertiary`}>{t(orchHint)}</span> : null}
    </div>
  );
}

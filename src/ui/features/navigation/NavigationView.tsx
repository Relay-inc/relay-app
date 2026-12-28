import { Fragment, useEffect, useRef, useState, type MouseEvent } from "react";
import {
  GENERAL,
  PINNED,
  type ConvRow,
  type FolderBlock,
  type ProjectBlock,
  type Section,
  type ViewRow,
} from "../../../domain/navigation/sidebar";
import { USAGE } from "../../../domain/navigation/views";
import { isTerminal } from "../../../domain/navigation/keys";
import { isCoordKey, pipeKey } from "../../../domain/orchestrator/rules";
import { pipeTone } from "../../../domain/pipeline/rules";
import { pausePipeline, pipeState } from "../../../application/pipeline/runner";
import { projectName } from "../../../application/workspace/vault";
import { agentOf, chatAgent } from "../../../application/agents/agents";
import { useNavigationStore } from "../../../application/navigation/store";
import {
  select,
  openProjectBoard,
  openProjectSettings,
  openProjectPanel,
  openArchive,
  openSettings,
  toast,
} from "../../../application/navigation/navigation";
import {
  sidebarModel,
  setFind,
  toggleProject,
  toggleSection,
  toggleUnfold,
  setSidebar,
  setViewHidden,
  sidebarCfg,
  viewsLayout,
  moreOn,
  hiddenViews,
  isDark,
  toggleTheme,
  addFolder,
  editFolder,
  renameFolder,
  deleteFolder,
  isPinned,
  togglePin,
} from "../../../application/navigation/sidebar";
import { markSeen, markUnseen, newChatHere } from "../../../application/conversations/chats";
import { useConversationsStore } from "../../../application/conversations/store";
import {
  canPhoneShare,
  canRemote,
  chatsOf,
  closedOf,
  label,
  remoteOf,
  sessionIdOf,
  terminalSessions,
} from "../../../application/conversations/selectors";
import { continueAgents, continueIn } from "../../../application/conversations/continue";
import { warmChatSearch } from "../../../application/conversations/search";
import { isPhoneShared } from "../../../application/conversations/phoneShare";
import {
  archiveAll,
  archiveChat,
  deleteChats,
  reopen,
  togglePhoneShare,
  toggleRemote,
} from "../../../application/conversations/actions";
import { usageSummary } from "../../../application/usage/usage";
import { useDerived } from "../../hooks/useDerived";
import { filesOn } from "../../../application/settings/settings";
import { useDismiss } from "../../hooks/useDismiss";
import { useT } from "../../hooks/useT";
import { useKeyLabel } from "../../hooks/useKeyLabel";
import { copyText } from "../../components/copy";
import { Icon } from "../../components/Icon";
import { recordNow, useRecordingStore } from "../../../application/calendar/recording";
import { openMeetingView } from "../../../application/calendar/meeting-view";
import { SidebarRow } from "./SidebarRow";
import { SidebarHead } from "./SidebarHead";
import { SidebarMenu, type MenuItem } from "./SidebarMenu";
import { FoundChats } from "./FoundChats";
import { SidebarFooter } from "./SidebarFooter";
import { FolderName } from "./FolderName";
import { useReorder } from "./useReorder";
import { DROP_LINE_AFTER } from "./rows";
import { closeWork, openWork } from "../../../application/today/work";
import { activeFolder, workspaceOf, workspaces } from "../../../application/navigation/workspaces";
import { moveChatTo, projectVault as homeOf } from "../../../application/navigation/migrate";
import { MigrateDialog } from "./MigrateDialog";
import { ProjectDialog, type ProjectAsk } from "./ProjectDialog";
import { chatCount, pagesView, setSidebarTab, sidebarTab } from "../../../application/navigation/pages";
import { PagesView } from "./PagesView";
import { vaultName } from "../../../application/workspace/vault";
import "../../styles/navigation.css";

// a view's menu has its key in `chatKey`, a folder's its id
type MenuTarget = {
  x: number;
  y: number;
  chatKey: string;
  project: string | null;
  kind: "conv" | "proj" | "folder" | "view" | "more" | "ctx"; // ctx: a context's heading, `chatKey` its name
};

// every conversation row's key, in folders and projects too, folded or not
const convKeys = (sections: Section[]) =>
  sections.flatMap(section =>
    [section, ...section.folders, ...section.projects, ...section.projects.flatMap(p => p.folders)].flatMap(block =>
      block.convs.map(row => row.key),
    ),
  );

/** The whole left sidebar: search, the sections with their conversations, the footer buttons and the right-click menu.
 *  The rows come from the application (sidebarModel); the drag to reorder and the menu live here. */
export function NavigationView({ className }: { className: string }) {
  const { t } = useT();
  const recPhase = useRecordingStore(s => s.phase);
  const recMeeting = useRecordingStore(s => (s.phase === "recording" ? s.meeting : null));
  const { views, sections } = useDerived(() => sidebarModel());
  const usage = useDerived(() => usageSummary());
  const layout = useDerived(() => viewsLayout());
  const hidden = useDerived(() => hiddenViews());
  const more = useDerived(() => moreOn());
  const dark = useDerived(() => isDark());
  const workspace = useDerived(() => vaultName(activeFolder()));
  const tab = useDerived(() => sidebarTab());
  const files = useDerived(filesOn);
  const chatsN = useDerived(() => chatCount());
  const pagesN = useDerived(() => pagesView().total);
  const tabKey = useKeyLabel("app.sidebarTab");
  const archiveKey = useKeyLabel("app.closeChat");
  const selected = useNavigationStore(s => s.selected);
  const update = useNavigationStore(s => s.update);
  const find = useNavigationStore(s => s.sidebar.find);
  const root = useRef<HTMLDivElement>(null);
  const menuElement = useRef<HTMLDivElement>(null);
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const [migrating, setMigrating] = useState<{ project: string; to: string; mode: "move" | "copy" } | null>(null);
  const [projectAsk, setProjectAsk] = useState<ProjectAsk | null>(null);
  const { press, dropzone, unlessDragged, reordering } = useReorder(root, layout === "icons");
  // the conversations there were when the sidebar first showed: only one added after that rises into place
  const [known] = useState(
    () => new Set([...Object.keys(useConversationsStore.getState().chats), ...convKeys(sections)]),
  );

  // the selected row stays in sight, also when it is selected from elsewhere
  useEffect(() => {
    root.current?.querySelector(`[data-key="${CSS.escape(selected)}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  // ---------- the right-click menu
  // the "…" toggles its own dropdown: the click that opens it must not also close it
  useDismiss(menuElement, !!menu, () => setMenu(null), { inside: target => !!target.closest("[data-more]") });
  const openMenu = (target: Omit<MenuTarget, "x" | "y">) => (e: MouseEvent) => {
    e.preventDefault();
    setMenu({ ...target, x: e.clientX, y: e.clientY });
  };
  const viewMenuItems = (target: MenuTarget): MenuItem[] => {
    const name = views.find(view => view.key === target.chatKey)?.name ?? "";
    return [
      { id: "hide", label: t("nav.hide", { name }) },
      { id: "layout", label: t(layout === "icons" ? "nav.asList" : "nav.asIcons") },
      ...(sidebarCfg().order?.length ? [{ id: "resetorder", label: t("nav.resetOrder") }] : []),
      ...(hidden.length
        ? [
            { id: "more", label: t(more ? "nav.hideMore" : "nav.showMore") },
            { id: "", label: t("nav.hidden"), head: true },
            ...hidden.map(view => ({ id: `show:${view.key}`, label: t("nav.show", { name: view.name }) })),
          ]
        : []),
      { id: "sidebarsettings", label: t("nav.sidebarSettings") },
    ];
  };
  const pickView = (target: MenuTarget, itemId: string) => {
    if (itemId === "hide") setViewHidden(target.chatKey, true);
    else if (itemId === "layout") setSidebar({ layout: layout === "icons" ? "list" : "icons" });
    else if (itemId === "resetorder") setSidebar({ order: [] });
    else if (itemId === "more") setSidebar({ more: !more });
    else if (itemId === "sidebarsettings") openSettings();
    else setViewHidden(itemId.slice("show:".length), false);
  };
  const unseenNow = (key: string) => useConversationsStore.getState().unseen.has(key);
  const menuItems = (target: MenuTarget): MenuItem[] => {
    if (target.kind === "view") return viewMenuItems(target);
    if (target.kind === "ctx")
      return [
        { id: "newproject", label: t("pages.newProject") },
        { id: "newcontext", label: t("pages.newContext") },
      ];
    if (target.kind === "more")
      return hidden.map(view => ({ id: view.key, label: view.name, icon: view.icon, mark: view.mark }));
    if (target.kind === "folder")
      return [
        { id: "new", label: t("nav.newChat") },
        { id: "renamefolder", label: t("nav.renameFolder") },
        { id: "deletefolder", label: t("nav.deleteFolder") },
      ];
    if (target.kind === "conv") {
      // the other workspaces it can move to, with its transcript; none for a terminal session or the orchestrator's
      const here = workspaceOf(target.chatKey);
      const others = here ? workspaces().filter(w => w.folder !== here) : [];
      const key = target.chatKey;
      const terminal = isTerminal(key);
      const conversation = useConversationsStore.getState().chats[key];
      const project = terminal
        ? terminalSessions().find(session => session.key === key)?.project
        : conversation?.project;
      const where = project ? projectName(project) : t("general");
      const agent = terminal ? t("ctx.terminal") : (agentOf(chatAgent(key))?.name ?? "");
      const phone: MenuItem[] = [
        ...(canRemote(key) ? [{ id: "remote", label: t("ctx.remoteControl"), checked: !!remoteOf(key) }] : []),
        ...(canPhoneShare(key) ? [{ id: "phone", label: t("ctx.phoneShare"), checked: isPhoneShared(key) }] : []),
      ];
      const agents = continueAgents(key);
      const sep: MenuItem = { id: "", label: "", sep: true };
      return [
        { id: "", label: label(key), title: true, detail: [where, agent].filter(Boolean).join(" · ") },
        sep,
        // pinned: a tick in place of the pin, the way a Mac menu shows an option that is on
        { id: "pin", label: t("nav.pin"), icon: isPinned(key) ? "check" : "pin" },
        unseenNow(key)
          ? { id: "markread", label: t("mail.markRead"), icon: "read" }
          : { id: "markunread", label: t("mail.markUnread"), icon: "unread" },
        sep,
        { id: "assign", label: t("ctx.assign"), icon: "folder" },
        ...(others.length
          ? [
              {
                id: "",
                label: t("mig.moveTo"),
                icon: "folderMove",
                sub: [
                  {
                    id: "",
                    label: workspaces().find(w => w.folder === here)?.name ?? "",
                    checked: true,
                    disabled: true,
                  },
                  ...others.map(w => ({ id: `chatto:${w.folder}`, label: w.name, checked: false })),
                ],
              },
            ]
          : []),
        ...(agents.length
          ? [
              {
                id: "",
                label: t("continue.in"),
                icon: "chat",
                sub: agents.map(a => ({ id: `continue:${a.id}`, label: a.name })),
              },
            ]
          : []),
        ...(phone.length || sessionIdOf(key) ? [sep] : []),
        ...(phone.length ? [{ id: "", label: t("ctx.phone"), icon: "phone", sub: phone }] : []),
        ...(sessionIdOf(key) ? [{ id: "copyid", label: t("ctx.copyId"), icon: "copy" }] : []),
        sep,
        { id: "archivechat", label: t("ctx.archiveChat"), icon: "archive", hint: archiveKey },
        ...(terminal || isCoordKey(key) ? [] : [{ id: "delete", label: t("ctx.delete"), icon: "trash", danger: true }]),
      ];
    }
    const closed = closedOf(target.project);
    const recent: MenuItem[] = closed.length
      ? [
          { id: "", label: t("ctx.recent"), head: true },
          ...closed.map(chat => ({ id: `reopen:${chat.key}`, label: chat.title })),
        ]
      : [{ id: "", label: t("ctx.none"), head: true }];
    const anyOpen =
      chatsOf(target.project).length > 0 || terminalSessions().some(session => session.project === target.project);
    // the other workspaces it can move or be copied to
    const others = target.project ? workspaces().filter(w => w.folder !== homeOf(target.project ?? "")) : [];
    const to = (mode: "move" | "copy"): MenuItem[] => [
      { id: "", label: t(mode === "move" ? "mig.moveTo" : "mig.copyTo"), head: true },
      ...others.map(w => ({ id: `${mode}:${w.folder}`, label: w.name })),
    ];
    // its pipeline's state and actions, also for a project the sidebar no longer lists (reached from search)
    const pipe = target.project ? pipeState(target.project) : undefined;
    const pipeMenu: MenuItem[] = pipe
      ? [
          {
            id: "",
            label: t("pc.pipeline"),
            icon: "workflow",
            hint: pipeTone(pipe) === "paused" ? t("pp.paused") : "",
            sub: [
              pipe.paused
                ? { id: "pipe:resume", label: t("pp.resume"), icon: "play" }
                : { id: "pipe:pause", label: t("pp.pause"), icon: "pause" },
              { id: "pipe:open", label: t("po.open"), icon: "chat" },
              { id: "pipe:board", label: t("ps.board"), icon: "board" },
              { id: "", label: "", sep: true },
              { id: "pipe:settings", label: t("nav.pipeSettings"), icon: "gear" },
            ],
          },
        ]
      : [];
    return [
      { id: "new", label: t("nav.newChat") },
      { id: "newfolder", label: t("nav.newFolder") },
      ...pipeMenu,
      ...(anyOpen ? [{ id: "archiveall", label: t("ctx.archiveAll") }] : []),
      ...(others.length ? [...to("move"), ...to("copy")] : []),
      ...recent,
      {
        id: "archive",
        label: t("ctx.archiveOf", { name: target.project ? projectName(target.project) : t("general") }),
      },
    ];
  };
  const pick = async (target: MenuTarget, itemId: string) => {
    setMenu(null);
    if (target.kind === "view") pickView(target, itemId);
    else if (itemId === "newproject")
      // the new project shows in Chats by its first conversation
      setProjectAsk({ kind: "project", context: target.chatKey, then: key => select(newChatHere(key)) });
    else if (itemId === "newcontext") setProjectAsk({ kind: "context" });
    else if (target.kind === "more") select(itemId);
    else if (target.kind === "folder") pickFolder(target, itemId);
    else if (itemId === "pin") togglePin(target.chatKey);
    else if (itemId === "assign") {
      await select(target.chatKey);
      openProjectPanel();
    } else if (itemId === "markread") markSeen(target.chatKey);
    else if (itemId === "markunread") markUnseen(target.chatKey);
    else if (itemId === "copyid") copyText(sessionIdOf(target.chatKey));
    else if (itemId === "remote") toggleRemote(target.chatKey);
    else if (itemId === "phone") togglePhoneShare(target.chatKey);
    else if (itemId === "archivechat") archiveChat(target.chatKey);
    else if (itemId === "delete") deleteChats([target.chatKey]);
    else if (itemId.startsWith("continue:")) void continueIn(target.chatKey, itemId.slice("continue:".length));
    else if (itemId.startsWith("chatto:")) {
      const error = await moveChatTo(target.chatKey, itemId.slice("chatto:".length));
      if (error) toast(error);
    } else if (itemId === "new") select(newChatHere(target.project));
    else if (itemId === "newfolder") addFolder(target.project ?? "");
    else if (itemId.startsWith("pipe:") && target.project) pickPipe(target.project, itemId.slice("pipe:".length));
    else if (itemId === "archiveall") archiveAll(target.project);
    else if (itemId === "archive") openArchive(target.project);
    else if (/^(move|copy):/.test(itemId) && target.project)
      setMigrating({
        project: target.project,
        mode: itemId.startsWith("move") ? "move" : "copy",
        to: itemId.slice(itemId.indexOf(":") + 1),
      });
    else reopen(itemId.slice("reopen:".length));
  };

  const pickPipe = (project: string, action: string) => {
    if (action === "pause" || action === "resume") void pausePipeline(project, action === "pause");
    else if (action === "open") void select(pipeKey(project));
    else if (action === "board") void openProjectBoard(project);
    else void openProjectSettings(project);
  };
  const pickFolder = (target: MenuTarget, itemId: string) => {
    if (itemId === "new") select(newChatHere(target.project, target.chatKey));
    else if (itemId === "renamefolder") editFolder(target.chatKey);
    else deleteFolder(target.chatKey);
  };

  // middle-click on a conversation archives it, like closing a browser tab
  const closeOnMiddleClick = (chatKey: string) => (e: MouseEvent) => {
    if (e.button !== 1) return;
    e.preventDefault();
    archiveChat(chatKey);
  };

  // ---------- rows
  const renderView = (view: ViewRow, tile: boolean) => (
    <SidebarRow
      key={view.key}
      kind={tile ? "tile" : "view"}
      data-key={view.key}
      data-view={view.key}
      icon={view.icon ?? ""}
      svg={view.mark ?? ""}
      box="0 0 24 24"
      name={view.name}
      meta={view.meta}
      unseen={view.unseen}
      trail={view.trail}
      selected={selected === view.key}
      {...dropzone("view", view.key)}
      onPointerDown={press("view", view.key)}
      onClick={unlessDragged(() => select(view.key))}
      onContextMenu={openMenu({ chatKey: view.key, project: null, kind: "view" })}
    />
  );
  // the switched-off views stay reachable: "…" after the views opens them in a dropdown below it
  const openMore = (e: MouseEvent<HTMLElement>) => {
    if (menu?.kind === "more") return setMenu(null);
    const box = e.currentTarget.getBoundingClientRect();
    setMenu({ x: box.left, y: box.bottom + 2, chatKey: "", project: null, kind: "more" });
  };
  const renderMore = (tile: boolean) =>
    hidden.length && more ? (
      <SidebarRow
        kind={tile ? "tile" : "view"}
        data-more
        icon="more"
        name={t("nav.moreViews")}
        selected={hidden.some(view => view.key === selected)}
        onClick={openMore}
      />
    ) : null;
  // the views on top: rows with their names, or a row of icons
  const renderViews = () =>
    layout === "icons" ? (
      <div className="flex flex-wrap gap-0.5 pb-1.5">
        {views.map(view => renderView(view, true))}
        {renderMore(true)}
      </div>
    ) : (
      <>
        {views.map(view => renderView(view, false))}
        {renderMore(false)}
      </>
    );
  const renderConversation = (row: ConvRow, indent: boolean, nested = false) =>
    row.work ? (
      // Today's work in progress: opens Today on it, closing discards it; not dragged, no conversation menu
      <SidebarRow
        key={row.key}
        kind="conv"
        data-kind="work"
        data-key={row.key}
        icon={row.icon ?? "chat"}
        name={row.title}
        selected={row.selected}
        unseen={false}
        indent={indent}
        closable={row.closable}
        closing={false}
        trail={row.trail}
        subs={0}
        subsTitle=""
        mark=""
        onClick={() => openWork(row.key)}
        onClose={() => closeWork(row.key)}
      />
    ) : (
      <SidebarRow
        key={row.key}
        kind="conv"
        data-kind="conv"
        data-key={row.key}
        data-parent={row.parent}
        data-project={row.project}
        data-folder={row.folder}
        title={row.term ? t("nav.inTerminal") : undefined}
        icon={row.term ? "term" : "chat"}
        svg={row.glyph}
        name={row.title}
        selected={row.selected}
        unseen={row.unseen}
        indent={indent}
        nested={nested}
        closable={row.closable}
        closing={row.closing}
        trail={row.trail}
        sub={row.sub}
        subs={row.subs}
        subsTitle={row.subsTitle}
        mark={row.orch ? t("nav.orchWorker") : ""}
        hint={row.vault || row.pinnedIn}
        hintTitle={row.vault ? t("nav.inRemoved", { name: row.vault }) : undefined}
        {...dropzone("conv", row.key)}
        onPointerDown={press("conv", row.key, row.parent)}
        onClick={unlessDragged(() => select(row.key))}
        onAuxClick={closeOnMiddleClick(row.key)}
        onContextMenu={openMenu({ chatKey: row.key, project: null, kind: "conv" })}
        closeTitle={t("ctx.archiveChat")}
        rise={!known.has(row.key)}
        onClose={unlessDragged(() => archiveChat(row.key))}
      />
    );
  // a folder under a project (`indent`) or under Algemeen, its conversations one step further in; the folder's name typed
  // in place while it is being named
  const renderFolder = (folder: FolderBlock, indent: boolean) => (
    <Fragment key={folder.id}>
      {folder.editing ? (
        <FolderName name={folder.name} indent={indent} onDone={name => renameFolder(folder.id, name)} />
      ) : (
        <SidebarRow
          kind="folder"
          data-kind="folder"
          data-folder={folder.id}
          data-project={folder.project}
          aria-expanded={folder.open}
          icon="folder"
          name={folder.name}
          indent={indent}
          unseen={!folder.open && folder.unseen}
          trail={folder.open ? "" : folder.trail}
          meta={!folder.open && folder.count ? { kind: "count", n: folder.count } : undefined}
          addTitle={t("nav.newChatIn", { name: folder.name })}
          {...dropzone("folder", folder.id)}
          onClick={unlessDragged(() => toggleSection(folder.id))}
          onContextMenu={openMenu({ chatKey: folder.id, project: folder.project || null, kind: "folder" })}
          onAdd={unlessDragged(() => select(newChatHere(folder.project || null, folder.id)))}
        />
      )}
      {folder.open ? folder.convs.map(row => renderConversation(row, true, indent)) : null}
    </Fragment>
  );
  const renderProject = (project: ProjectBlock, tint: Section["tint"]) => {
    // its pipeline is a chip on the row, open or shut: a click opens the pipeline's conversation
    const pipe = project.pipe;
    return (
      <Fragment key={project.name}>
        <SidebarRow
          kind="proj"
          data-kind="proj"
          data-project={project.name}
          data-context={project.context}
          tint={tint}
          name={project.label}
          img={project.img ?? null}
          emoji={project.emoji ?? ""}
          unseen={project.unseen}
          trail={project.trail}
          addTitle={project.addTitle}
          folded={!project.open}
          chip={pipe ? { ...pipe, onClick: () => void select(pipe.key) } : undefined}
          onFold={() => toggleProject(project.name)}
          {...dropzone("proj", project.name)}
          onPointerDown={press("proj", project.name, project.context)}
          onClick={unlessDragged(() => openProjectBoard(project.name))}
          onContextMenu={openMenu({ chatKey: "", project: project.name, kind: "proj" })}
          onAdd={unlessDragged(() => select(newChatHere(project.name)))}
        />
        {project.open ? project.folders.map(folder => renderFolder(folder, true)) : null}
        {project.open ? project.convs.map(row => renderConversation(row, true)) : null}
        {project.open && project.fold ? (
          <SidebarRow
            kind="fold"
            indent
            name={project.fold}
            onClick={unlessDragged(() => toggleUnfold(project.name))}
          />
        ) : null}
      </Fragment>
    );
  };
  const renderSection = (section: Section) => {
    const { dragging, drop } = dropzone("sec", section.id);
    return (
      <div
        key={section.id}
        className={`mt-3 ${dragging ? "opacity-40" : ""} ${drop === "after" ? DROP_LINE_AFTER : ""} ${drop === "in" ? "rounded-md ring-1 ring-inset ring-accent" : ""}`}
        data-drop={section.id}
      >
        <SidebarHead
          label={section.label}
          tint={section.tint}
          count={section.count}
          collapsed={section.collapsed}
          dropBefore={drop === "before"}
          onPointerDown={section.id === PINNED ? undefined : press("sec", section.id)}
          onClick={unlessDragged(() => toggleSection(section.id))}
          onContextMenu={
            section.id === PINNED
              ? undefined
              : openMenu(
                  section.id === GENERAL
                    ? { chatKey: "", project: null, kind: "proj" }
                    : { chatKey: section.id, project: null, kind: "ctx" },
                )
          }
          onAdd={section.add === undefined ? undefined : unlessDragged(() => select(newChatHere(section.add || null)))}
        />
        {section.open ? (
          <>
            {section.folders.map(folder => renderFolder(folder, false))}
            {section.convs.map(row => renderConversation(row, false))}
            {section.projects.map(project => renderProject(project, section.tint))}
          </>
        ) : null}
      </div>
    );
  };

  return (
    <div ref={root} className={`relay-sidebar ${className}`} data-reordering={reordering || undefined}>
      <div className="h-12 flex-none flex items-center justify-end gap-0.5 pr-2.5" data-tauri-drag-region>
        <button
          className="btn-icon relative"
          title={t("rec.recordHelp")}
          aria-label={t("rec.now")}
          disabled={recPhase === "saving"}
          onClick={() => (recMeeting ? openMeetingView(recMeeting) : void recordNow())}
        >
          <Icon name="users" className={`glyph size-4 ${recMeeting ? "text-late" : ""}`} />
          {recMeeting ? <span className="absolute top-1 right-1 size-1.5 rounded-full bg-late animate-pulse" /> : null}
        </button>
        <button
          className="btn-icon"
          title={t("nav.newChat")}
          aria-label={t("nav.newChat")}
          onClick={() => select(newChatHere(null))}
        >
          <Icon name="compose" className="glyph size-4" />
        </button>
      </div>
      <label className="flex items-center gap-2 mx-3 mb-1.5 h-7.5 px-2.5 rounded-lg bg-fill-2 text-tertiary">
        <Icon name="search" className="glyph size-3.5 flex-none stroke-2" />
        <input
          className="min-w-0 flex-1 text-[13px] text-label outline-none select-text placeholder:text-tertiary"
          value={find}
          placeholder={t(tab === "pages" ? "nav.searchPagesIn" : "nav.searchIn", { name: workspace })}
          onFocus={warmChatSearch}
          onChange={e => setFind(e.target.value)}
        />
      </label>
      {files ? (
        <div
          role="tablist"
          aria-label={t("nav.tabs")}
          className="flex items-center gap-4 mx-3 px-1.5 border-b border-separator"
        >
          {(["chats", "pages"] as const).map(id => (
            <button
              key={id}
              role="tab"
              aria-selected={tab === id}
              className={`h-7.5 -mb-px flex items-center gap-1.5 border-b-2 cursor-default ${tab === id ? "border-label text-label font-medium" : "border-transparent text-secondary hover:text-label"}`}
              onClick={() => setSidebarTab(id)}
            >
              {t(id === "chats" ? "nav.tabChats" : "nav.tabPages")}
              <span className="text-xs font-normal text-tertiary tabular-nums">{id === "chats" ? chatsN : pagesN}</span>
            </button>
          ))}
          <span className="flex-1" />
          <span className="text-xs text-tertiary" title={t("keys.app.sidebarTab")}>
            {tabKey}
          </span>
        </div>
      ) : null}
      <nav className="flex-1 overflow-y-auto px-2 pt-1.5 pb-4 flex flex-col gap-px">
        {renderViews()}
        {tab === "pages" ? <PagesView /> : sections.map(renderSection)}
        {tab === "chats" && find ? (
          <FoundChats find={find} onMenu={key => openMenu({ chatKey: key, project: null, kind: "conv" })} />
        ) : null}
      </nav>
      <SidebarFooter
        selected={selected === USAGE}
        level={usage?.level ?? ""}
        tip={usage ? `${t("nav.usage")}: ${usage.label}` : t("nav.usage")}
        dark={dark}
        onUsage={() => select(USAGE)}
        onTheme={toggleTheme}
        onSettings={openSettings}
        update={update}
      />
      {menu ? (
        <SidebarMenu ref={menuElement} x={menu.x} y={menu.y} items={menuItems(menu)} onPick={id => pick(menu, id)} />
      ) : null}
      {migrating ? (
        <MigrateDialog {...migrating} from={homeOf(migrating.project)} onClose={() => setMigrating(null)} />
      ) : null}
      {projectAsk ? <ProjectDialog ask={projectAsk} onClose={() => setProjectAsk(null)} /> : null}
    </div>
  );
}

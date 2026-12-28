import type { BoardRef } from "../../domain/board/types";
import type { Folder } from "../../domain/navigation/sidebar-folders";
import type { Touch } from "../../domain/graph/types";
import type { UnsavedPage } from "../../domain/workspace/types";
import { WAIT, type Back, type Drawer, type TabId, type Tool, type Toast } from "../../domain/navigation/views";
import { storage } from "../../infrastructure/storage";
import { isPrimary } from "../../infrastructure/window";
import { makeStore } from "../make-store";

/** Moving around the main window: what is open, the right drawer and its detail, the overlays, and the sidebar's own state. */
type NavigationState = {
  selected: string; // the open conversation or view (`sel`)
  drawer: Drawer; // the right drawer: what it shows, "" while closed
  lastTab: TabId; // the project panel's tab shown last: the panel button opens on it
  kept: Record<string, Drawer>; // per conversation, its own drawer (ownDrawer) open when it was left, for when it opens again
  tool: Tool | null; // set while a project's board or PRs, opened from its title bar, is what the middle column shows
  projectPanel: boolean; // the conversation's project panel under the title
  agentPage: string; // a subagent of the open conversation shown as its page (openAgent), "" otherwise
  orchDetail: boolean; // the open conversation is a worker shown as its page next to the orchestrator's workers (openWorker)
  toast: Toast | null;
  archiveFind: string; // what the Archive view is searched for
  archiveOf: { project: string | null } | null; // the project the Archive view is filtered on (null Algemeen), null for all
  zoom: string; // the image shown large
  quickAsk: boolean; // Cmd-K
  quickText: string; // what Cmd-K opens with typed (a relay://ask link), "" for an empty field
  lastProject: string | null; // the vault project last shown, so its linked board opens with the board view
  update: string; // the Relay version the last update check found, "" for none: a dot on the settings button
  // a page opened from a conversation or a view: what Back goes to (backAfter), null when there is none
  back: Back | null;
  // The details: a PR and a mail open next to their list, a card in the ticket window over the board.
  panel: {
    modal: string; // the card key shown in the ticket window over the board, "" for none
    prOpen: string; // the PR key shown in the Pull requests view, "" for none
    mailOpen: string; // the mail key shown in the Mail view, "" for none
    detail: Record<string, unknown>; // the last answer per key: shown at once, a fresh one follows
    err: string;
    cardRefs: Record<string, BoardRef>;
    acting: boolean; // a card action (comment, status, files) is running: the panel is inert meanwhile
    actErr: string;
  };
  unsavedPages: Record<string, UnsavedPage>; // per page, what was typed in it and is not in its file (keepUnsaved)
  // the sidebar: the search text, folded sections and projects, and the order the user dragged
  sidebar: {
    find: string;
    collapsed: Record<string, boolean>;
    unfolded: Set<string>; // projects whose conversations past the first five are shown
    secOrder: string[]; // sections
    projOrder: Record<string, string[]>; // projects within a section
    convOrder: Record<string, string[]>; // conversations per project or folder (or "" for Algemeen)
    pinned: string[]; // conversations and terminal sessions pinned above the sections, by key
    folders: Record<string, Folder[]>; // the folders per project (or "" for Algemeen)
    editing: string; // the folder whose name is being typed, "" for none
    // the vault folder the sidebar shows, "" for the main vault: kept here, not in the settings, which the settings
    // window saves whole from its own copy
    workspace: string;
    pagesOpen: Set<string>; // the Pages tab's unfolded folders and projects, by path; kept over a restart
    pagesFiles: Record<string, boolean>; // per workspace folder: its Pages tab shows the folders (Show files); kept
    touches: Touch[]; // the notes conversations read and wrote this week, for the Pages tab's Recent
    recentRemoved: Record<string, Record<string, number>>; // per workspace root: the notes taken off Recent, when; kept over a restart
    tab: "chats" | "pages"; // the sidebar's tab, kept here for the same reason as `workspace`
  };
};

export const useNavigationStore = makeStore<NavigationState>(() => ({
  selected: (isPrimary() && storage.get<string>("sel", "")) || WAIT, // a window Cmd-N opened starts on Today
  drawer: "",
  lastTab: "files",
  kept: {},
  tool: null,
  projectPanel: false,
  agentPage: "",
  orchDetail: false,
  toast: null,
  archiveFind: "",
  archiveOf: null,
  zoom: "",
  quickAsk: false,
  quickText: "",
  lastProject: null,
  update: "",
  back: null,
  panel: {
    modal: "",
    prOpen: "",
    mailOpen: "",
    detail: {},
    err: "",
    cardRefs: {},
    acting: false,
    actErr: "",
  },
  unsavedPages: {},
  sidebar: {
    find: "",
    collapsed: storage.get<Record<string, boolean>>("collapsed", {}),
    unfolded: new Set(),
    secOrder: storage.get<string[]>("secOrder", ["Algemeen"]),
    projOrder: storage.get<Record<string, string[]>>("projOrder", {}),
    convOrder: storage.get<Record<string, string[]>>("convOrder", {}),
    pinned: storage.get<string[]>("pinned", []),
    folders: storage.get<Record<string, Folder[]>>("folders", {}),
    editing: "",
    workspace: storage.get<string>("workspace", ""),
    pagesOpen: new Set(storage.get<string[]>("pagesOpen", [])),
    pagesFiles: storage.get<Record<string, boolean>>("pagesFiles", {}),
    touches: [],
    recentRemoved: storage.get<Record<string, Record<string, number>>>("recentRemoved", {}),
    tab: storage.get<"chats" | "pages">("sidebarTab", "chats"),
  },
}));
// the sidebar as another Relay window arranged it
for (const key of ["collapsed", "secOrder", "projOrder", "convOrder", "pinned", "folders", "workspace"] as const)
  storage.watch(key, () =>
    useNavigationStore.setState(draft => {
      Object.assign(draft.sidebar, { [key]: storage.get<unknown>(key, draft.sidebar[key]) });
    }),
  );
storage.watch("sidebarTab", () =>
  useNavigationStore.setState(draft => {
    draft.sidebar.tab = storage.get<"chats" | "pages">("sidebarTab", draft.sidebar.tab);
  }),
);

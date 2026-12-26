import { useEffect, useRef, useState } from "react";
import {
  Annotation,
  Compartment,
  EditorState,
  StateEffect,
  StateField,
  Transaction,
  type Range,
} from "@codemirror/state";
import { Decoration, EditorView, WidgetType, keymap, drawSelection, type DecorationSet } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import {
  adoptPage,
  openNoteLink,
  keepUnsaved,
  LINE,
  onHeading,
  pageClosed,
  pageTextIs,
  readPage,
  savePage,
  takeHeading,
  unsavedOf,
  watchPage,
  workspacePaths,
  type PageFile,
} from "../../../application/navigation/pages";
import { attachDest, attachPaths, forgetEmbeds } from "../../../application/navigation/embeds";
import { dropTarget } from "../../../application/conversations/attachments";
import { dropText, headingAt } from "../../../domain/workspace/embeds";
import { headAfter, lineChanges, merge3, oneChange } from "../../../domain/workspace/merge";
import { LOCAL, openSharedPage, type Peer, type SharedPage } from "../../../application/workspace/coedit";
import { yAnchor, ySpan } from "../../../application/workspace/anchors";
import { withFrontmatter } from "../../../domain/workspace/properties";
import { findQuote, type Span } from "../../../domain/workspace/comments";
import { useT } from "../../hooks/useT";
import { livePreview, showMarkdown } from "./livePreview";
import { baseBlocks } from "./baseBlocks";
import { formatting, type FormatWords } from "./formatting";
import { useEditorStore } from "../../../application/navigation/editor";
import { loadTypes, registryOf } from "../../../application/types/types";
import { loadRows } from "../../../application/collections/collections";
import { activeFolder } from "../../../application/navigation/workspaces";
import { existingTyped, newTypedNote } from "../../../application/navigation/kb";
import { blockEditing, type BlockWords } from "./blocks";
import { attachEditing, embeds, pickAndEmbed } from "./embeds";
import { fileDrop } from "./fileDrop";
import "../../styles/page-editor.css";

const SAVE_AFTER = 1000; // ms after the last keystroke

/** Writes new frontmatter (the page's properties edited) with what is typed in the body: one save, the same hash check. */
export type HeadWriter = { current: ((yaml: string) => Promise<void>) | null };
/** What the page around an editor asks of it: save now (`force` over a file that changed: Keep mine), new frontmatter, and
 *  the file's text in place of what is typed (Reload). */
type EditorApi = {
  write: (force?: boolean) => Promise<void>;
  setProperties: (yaml: string) => Promise<void>;
  reload: () => Promise<void>;
};
/** What a page's comments (ticket 11) ask of its editor, in body offsets: the selection to comment on, an anchor for it
 *  (Yjs relative positions on a shared document, else the offset with the quote), where an anchor is now, the
 *  commented text marked (`active` the open thread's) and a thread's text shown. */
export type CommentsApi = {
  selection: () => { from: number; to: number; quote: string } | null;
  anchor: (from: number, to: number) => unknown;
  locate: (anchor: unknown, quote: string) => Span;
  mark: (spans: { id: string; from: number; to: number }[], active: string | null) => void;
  reveal: (from: number, to: number) => void;
  /** The line of the file (from 1) at window height `y`: where the page is scrolled to, for the rail's outline. */
  lineAt: (y: number) => number;
};
/** The editor's side of a page's comments, and what it tells them: a selection made or gone, ⌘⌥M, a commented text
 *  clicked, the text changed (anchors move). */
export type CommentHooks = {
  onApi: (api: CommentsApi | null) => void;
  onSelect: (has: boolean) => void;
  onKey: () => void;
  onOpen: (id: string) => void;
  onEdited: () => void;
};
/** A page's file split into what comes before the body and the body, the way the page shows it. */
export type PageSplit = (text: string) => { head: string; body: string };

const MARK_FOR = 3000; // ms the lines changed outside stay marked
// a change the shared document made (another member, a file change taken in, an undo): not sent back to it
const fromDoc = Annotation.define<boolean>();
// the other members' cursors and selections on a shared document's page
const setPeers = StateEffect.define<DecorationSet>();
const peerMarks = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update: (marks, tr) => tr.effects.find(e => e.is(setPeers))?.value ?? marks.map(tr.changes),
  provide: field => EditorView.decorations.from(field),
});
class PeerCaret extends WidgetType {
  constructor(
    readonly name: string,
    readonly color: string,
  ) {
    super();
  }
  override eq(other: PeerCaret) {
    return other.name === this.name && other.color === this.color;
  }
  toDOM() {
    const caret = document.createElement("span");
    caret.className = "cm-peer";
    caret.style.borderColor = this.color;
    const label = document.createElement("span");
    label.className = "cm-peer-name";
    label.style.backgroundColor = this.color;
    label.textContent = this.name;
    caret.append(label);
    return caret;
  }
  override ignoreEvent() {
    return true;
  }
}
// the text comments are on
const setComments = StateEffect.define<DecorationSet>();
const commentMarks = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update: (marks, tr) => tr.effects.find(e => e.is(setComments))?.value ?? marks.map(tr.changes),
  provide: field => EditorView.decorations.from(field),
});
// the lines a change made outside Relay touched, marked for a moment with who made it
const markOutside = StateEffect.define<DecorationSet>();
const outsideMarks = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update: (marks, tr) => tr.effects.find(e => e.is(markOutside))?.value ?? marks.map(tr.changes),
  provide: field => EditorView.decorations.from(field),
});

/** A page's body as an editor: markdown with a live preview, saved a second after typing stops, on blur and with ⌘S.
 *  `head` is what comes before the body in the file (frontmatter, the title's heading) and goes back unchanged, unless
 *  the properties above set a new one through `headRef`. When the file changed on disk since it was read, nothing is
 *  written and a bar offers Reload or Keep mine. */
export function PageEditor({
  page,
  file,
  head,
  body,
  headRef,
  split,
  onPeers,
  comments,
}: {
  page: string;
  file: PageFile; // what `head` and `body` are the text of
  head: string;
  body: string;
  headRef: HeadWriter;
  split: PageSplit;
  onPeers?: (peers: Peer[]) => void; // who else is on the page, when it is a shared document
  comments?: CommentHooks;
}) {
  const { t } = useT();
  const [changed, setChanged] = useState(false);
  const [failed, setFailed] = useState("");
  const [generation, setGeneration] = useState(0); // a Reload makes a fresh editor from the file
  const api = useRef<EditorApi | null>(null);
  return (
    <div className="flex flex-col gap-3">
      {changed ? (
        <div role="alert" className="flex items-center gap-3 px-3 py-2 rounded-lg bg-fill-2 text-[13px]">
          <span className="flex-1 text-label">{t("page.changedOnDisk")}</span>
          <button
            className="h-7 px-2.5 rounded-md border border-separator hover:bg-fill"
            onClick={() => void api.current?.reload()}
          >
            {t("page.reload")}
          </button>
          <button
            className="h-7 px-2.5 rounded-md bg-accent text-on-accent hover:opacity-90"
            onClick={() => void api.current?.write(true)}
          >
            {t("page.keepMine")}
          </button>
        </div>
      ) : null}
      {failed ? <div className="err-box">{failed}</div> : null}
      <Editor
        key={generation}
        page={page}
        file={file}
        head={head}
        body={body}
        split={split}
        onPeers={onPeers}
        comments={comments}
        onReady={ready => {
          api.current = ready;
          headRef.current = ready?.setProperties ?? null;
        }}
        onReload={() => {
          setChanged(false);
          setFailed("");
          setGeneration(g => g + 1);
        }}
        onChanged={setChanged}
        onFailed={setFailed}
      />
    </div>
  );
}

/** The CodeMirror view, made once from the text it was given, or from what was typed here before and never saved: later
 *  reads of the same page (after a save) must not reset what is being typed, a Reload gives it a new key. */
function Editor(props: {
  page: string;
  file: PageFile;
  head: string;
  body: string;
  split: PageSplit;
  onPeers?: (peers: Peer[]) => void;
  comments?: CommentHooks;
  onReady: (api: EditorApi | null) => void; // null when it closes
  onReload: () => void; // the page holds the file's text now: a fresh editor shows it
  onChanged: (changed: boolean) => void;
  onFailed: (error: string) => void;
}) {
  const { t } = useT();
  const host = useRef<HTMLDivElement>(null);
  const [first] = useState(props); // what the editor was made from
  const hooks = useRef(props.comments); // the page's newest callbacks, called from the editor made once
  useEffect(() => {
    hooks.current = props.comments;
  });
  // the / menu's typed items and whether a typed title names a note already
  useEffect(() => {
    void loadTypes(activeFolder());
    void loadRows();
  }, []);
  const label = t("page.editor");
  const [by] = useState(() => ({
    relay: t("page.updatedLinks"),
    claude: t("page.updatedByClaude"),
    disk: t("page.updatedOnDisk"),
  }));
  const [words] = useState<BlockWords>(() => ({
    kind: kind => t(`block.${kind}`),
    turnInto: t("block.turnInto"),
    duplicate: t("block.duplicate"),
    remove: t("block.delete"),
    table: {
      rowGrip: t("table.rowGrip"),
      columnGrip: t("table.columnGrip"),
      rowAbove: t("table.rowAbove"),
      rowBelow: t("table.rowBelow"),
      moveUp: t("table.moveUp"),
      moveDown: t("table.moveDown"),
      deleteRow: t("table.deleteRow"),
      columnLeft: t("table.columnLeft"),
      columnRight: t("table.columnRight"),
      moveLeft: t("table.moveLeft"),
      moveRight: t("table.moveRight"),
      alignLeft: t("table.alignLeft"),
      alignCenter: t("table.alignCenter"),
      alignRight: t("table.alignRight"),
      deleteColumn: t("table.deleteColumn"),
    },
    handle: t("block.handle"),
    typed: {
      ask: type => t("slash.ask", { type }),
      create: (type, title) => t("slash.create", { type, title }),
      link: (type, title) => t("slash.link", { type, title }),
    },
  }));
  const [format] = useState<FormatWords>(() => ({
    toolbar: t("fmt.toolbar"),
    bold: t("fmt.bold"),
    italic: t("fmt.italic"),
    strike: t("fmt.strike"),
    code: t("fmt.code"),
    link: t("fmt.link"),
    target: t("fmt.target"),
    removeLink: t("fmt.removeLink"),
    turn: { label: t("block.turnInto"), kind: kind => t(`block.${kind}`) },
  }));
  const raw = useEditorStore(s => s.showMarkdown);
  const mode = useRef(new Compartment()); // Show markdown, changed while the editor lives
  const rawNow = useRef(raw);
  const apply = useRef<(on: boolean) => void>(() => {});
  useEffect(() => {
    rawNow.current = raw;
    apply.current(raw);
  }, [raw]);
  useEffect(() => {
    const { page, split, onReady, onReload, onChanged, onFailed, onPeers } = first;
    const kept = unsavedOf(page); // typed when this page was open before, and not in its file
    // a shared document's page (ticket 9): typed into its text after the head, not saved as a file
    let shared: SharedPage | null = null;
    let headLen = 0; // where the body starts in the document's text
    let closed = false;
    let dropped = false; // Reload: what is typed is not wanted
    const undoHistory = new Compartment();
    let head = kept?.head ?? first.head; // a property edited above replaces it
    // the file as this editor last read or wrote it, and its head and body: what a save is checked against
    let base = kept?.base ?? first.file;
    let headRead = kept?.headRead ?? head;
    let saved = kept?.saved ?? first.body;
    let timer = 0;
    let blocked = false; // changed on disk: no autosave until Reload or Keep mine
    // what this editor opened with, until it read or wrote the file itself: that text in the file is the save of the
    // editor before it, which went through after this one opened
    let opened = kept ? kept.head + kept.body : null;
    const unsaved = () => head !== headRead || view.state.doc.toString() !== saved;
    // saves and looks at the file run one after another: none sees the file halfway another
    let turn = Promise.resolve();
    const inTurn = (job: () => Promise<void>) => (turn = turn.then(job).catch((e: unknown) => onFailed(String(e))));
    const write = (force = false) => {
      window.clearTimeout(timer);
      return inTurn(async () => {
        if (shared || dropped) return; // a shared document's file: the Mac's documents write it
        if ((blocked || !unsaved()) && !force) return;
        const nextHead = head;
        const text = view.state.doc.toString();
        const file = await savePage(page, nextHead + text, base, force);
        if (file === "changed") {
          blocked = true;
          onChanged(true);
          return;
        }
        base = file;
        headRead = nextHead;
        saved = text;
        opened = null;
        blocked = false;
        onChanged(false);
        onFailed("");
      });
    };
    // a change of the text that is not typing: not undone with ⌘Z, not sent back to the shared document
    const show = (c: { from: number; to: number; insert: string }) => {
      if (c.from !== c.to || c.insert)
        view.dispatch({ changes: c, annotations: [fromDoc.of(true), Transaction.addToHistory.of(false)] });
    };
    const setProperties = (yaml: string) => {
      // split again: a title or frontmatter typed in the body since the page opened is part of the head by now
      const now = split(shared ? shared.text.toString() : head + view.state.doc.toString());
      const next = withFrontmatter(now.head, yaml);
      show(oneChange(view.state.doc.toString(), now.body));
      if (shared) {
        const { text } = shared;
        const c = oneChange(now.head, next);
        text.doc!.transact(() => {
          if (c.to > c.from) text.delete(c.from, c.to - c.from);
          if (c.insert) text.insert(c.from, c.insert);
        }, LOCAL);
        headLen = next.length;
        head = headRead = next;
        pageTextIs(page, text.toString());
        return Promise.resolve();
      }
      head = next;
      return write();
    };
    const reload = () =>
      inTurn(async () => {
        const file = await readPage(page);
        if ("err" in file) return onFailed(file.err);
        dropped = true;
        adoptPage(page, file);
        onReload();
      });
    onReady({ write, setProperties, reload });
    const view = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc: kept?.body ?? first.body,
        extensions: [
          undoHistory.of(history()),
          drawSelection(),
          EditorView.lineWrapping,
          markdown({ base: markdownLanguage }),
          mode.current.of(showMarkdown.of(rawNow.current)),
          livePreview(link => void openNoteLink(link)),
          formatting(format),
          embeds(page),
          baseBlocks(page),
          attachEditing(page),
          blockEditing(
            words,
            () => workspacePaths(),
            (v, at) => pickAndEmbed(page, v, at),
            {
              types: () => registryOf(activeFolder()),
              existing: existingTyped,
              make: (type, title, link) => newTypedNote(type, title, page, link),
            },
          ), // before the keymap below: Tab in a table moves between cells
          keymap.of([
            { key: "Mod-Alt-m", run: () => (hooks.current?.onKey(), true) },
            // on a shared document ⌘Z undoes only what was typed here (Y.UndoManager with this Mac's origin)
            { key: "Mod-z", run: () => !!shared && (shared.undo.undo(), true) },
            { key: "Mod-Shift-z", run: () => !!shared && (shared.undo.redo(), true) },
            { key: "Mod-y", run: () => !!shared && (shared.undo.redo(), true) },
            {
              key: "Mod-s",
              run: () => {
                void write();
                return true;
              },
            },
            indentWithTab,
            // ⌘[ goes back from the page (the app's key), not outdent: ⇧⇥ does that
            ...defaultKeymap.filter(binding => binding.key !== "Mod-["),
            ...historyKeymap,
          ]),
          outsideMarks,
          peerMarks,
          commentMarks,
          EditorView.domEventHandlers({
            mousedown: e => {
              const id = (e.target as HTMLElement).closest?.("[data-comment]")?.getAttribute("data-comment");
              if (id) hooks.current?.onOpen(id);
              return false;
            },
          }),
          EditorView.contentAttributes.of({ "aria-label": label, spellcheck: "true" }),
          EditorView.updateListener.of(u => {
            const fromShared = u.transactions.some(tr => tr.annotation(fromDoc));
            if (shared && u.docChanged && !fromShared) {
              // typed here: into the document's text, each change from the end so the positions before it hold
              const { text } = shared;
              const changes: [number, number, string][] = [];
              u.changes.iterChanges((from, to, _f, _t, insert) => changes.push([from, to, insert.toString()]));
              text.doc!.transact(() => {
                for (const [from, to, insert] of changes.reverse()) {
                  if (to > from) text.delete(headLen + from, to - from);
                  if (insert) text.insert(headLen + from, insert);
                }
              }, LOCAL);
            }
            if (shared && (u.selectionSet || (u.docChanged && !fromShared))) {
              const { anchor, head: at } = u.state.selection.main;
              shared.cursor(headLen + anchor, headLen + at);
            }
            if (u.selectionSet) hooks.current?.onSelect(!u.state.selection.main.empty);
            if (u.docChanged) hooks.current?.onEdited();
            if (u.docChanged) {
              window.clearTimeout(timer);
              timer = window.setTimeout(() => void write(), SAVE_AFTER);
            }
            if (u.focusChanged && !u.view.hasFocus) void write();
          }),
        ],
      }),
    });
    apply.current = on => view.dispatch({ effects: mode.current.reconfigure(showMarkdown.of(on)) });
    // files dragged in from Finder: the line they would land on, then copied into the attachments folder and embedded
    forgetEmbeds(page);
    const drop = fileDrop(view, {
      dest: () => attachDest(page),
      add: async (paths, at) => {
        const links = await attachPaths(page, paths);
        if (!links.length) return;
        const { from, insert } = dropText(view.state.doc.toString(), at, links);
        view.dispatch({
          changes: { from, insert },
          selection: { anchor: from + insert.length - 1 },
          userEvent: "input.drop",
        });
      },
    });
    const stopDrops = dropTarget(drop);
    // Open on an embedded section: the page opens with the cursor on that heading
    const reveal = () => {
      const heading = takeHeading(page);
      if (heading?.startsWith(LINE)) {
        // a line of the file (⌘K's content match): the body starts after the head's lines
        const [line, edge] = heading.slice(LINE.length).split(":");
        const n = Number(line) - (head.split("\n").length - 1);
        const at = view.state.doc.line(Math.min(Math.max(n, 1), view.state.doc.lines)).from;
        const y = edge === "top" ? ({ y: "start", yMargin: 24 } as const) : ({ y: "center" } as const);
        view.dispatch({ selection: { anchor: at }, effects: EditorView.scrollIntoView(at, y) });
        view.focus();
        return;
      }
      const at = heading === undefined ? null : headingAt(view.state.doc.toString(), heading);
      if (at !== null)
        view.dispatch({
          selection: { anchor: at },
          effects: EditorView.scrollIntoView(at, { y: "start", yMargin: 24 }),
        });
    };
    reveal();
    const stopHeadings = onHeading(p => p === page && reveal());
    // the page's comments: in body offsets; a shared document's anchors are on its whole text, after the head
    hooks.current?.onApi({
      selection: () => {
        const { from, to } = view.state.selection.main;
        return from === to ? null : { from, to, quote: view.state.sliceDoc(from, to) };
      },
      anchor: (from, to) => (shared ? yAnchor(shared.text, headLen + from, headLen + to) : { o: from }),
      locate: (anchor, quote) => {
        if (shared && (anchor as { y?: unknown } | null)?.y) {
          const span = ySpan(shared.text, anchor);
          return span && span.from >= headLen ? { from: span.from - headLen, to: span.to - headLen } : null;
        }
        return findQuote(view.state.doc.toString(), quote, Number((anchor as { o?: number } | null)?.o ?? 0));
      },
      mark: (spans, active) => {
        const end = view.state.doc.length;
        const marks = spans
          .filter(s => s.from < s.to && s.to <= end)
          .map(s =>
            Decoration.mark({
              class: s.id === active ? "cm-comment cm-comment-active" : "cm-comment",
              attributes: { "data-comment": s.id },
            }).range(s.from, s.to),
          );
        view.dispatch({ effects: setComments.of(Decoration.set(marks, true)) });
      },
      reveal: (from, to) =>
        view.dispatch({
          selection: { anchor: from, head: to },
          effects: EditorView.scrollIntoView(from, { y: "center" }),
        }),
      lineAt: y =>
        view.state.doc.lineAt(view.lineBlockAtHeight(y - view.documentTop).from).number + head.split("\n").length - 1,
    });
    // the file changed outside Relay (Claude, Obsidian, a shared round): merged into what is typed when the two did not
    // change the same lines, else the bar. Not undoable with ⌘Z: it is not the user's edit.
    // `who` changed it, unknown when the page just opened: then nothing is marked.
    let unmark = 0;
    const look = async (who?: keyof typeof by) => {
      if (blocked || shared || closed) return; // the bar is up: Reload or Keep mine decides
      const file = await readPage(page);
      if ("err" in file || file.hash === base.hash || shared || closed) return; // gone: the next save says so
      const theirs = split(file.text);
      if (kept && file.text === opened) {
        base = file;
        headRead = kept.head;
        saved = kept.body;
        opened = null;
        adoptPage(page, file);
        return;
      }
      const typed = view.state.doc.toString();
      const nextHead = theirs.head === headRead ? head : head === headRead || theirs.head === head ? theirs.head : null;
      const merged = nextHead === null ? null : merge3(saved, typed, theirs.body);
      if (nextHead === null || merged === null) {
        blocked = true;
        onChanged(true);
        return;
      }
      const changes = lineChanges(typed, merged);
      // where each change lands in the new text: its first line gets the mark
      const starts: number[] = [];
      let shift = 0;
      for (const c of changes) {
        if (c.insert.trim()) starts.push(c.from + shift); // a removal leaves nothing to mark
        shift += c.insert.length - (c.to - c.from);
      }
      saved = theirs.body;
      head = nextHead;
      headRead = theirs.head;
      base = file;
      opened = null;
      adoptPage(page, file);
      view.dispatch({ changes, annotations: Transaction.addToHistory.of(false) });
      if (head !== headRead) void write(); // a property edited here that the file does not have yet
      if (!who) return;
      const mark = Decoration.line({ class: "cm-outside", attributes: { "data-by": by[who] } });
      const doc = view.state.doc;
      const marks: Range<Decoration>[] = starts.map(at => mark.range(doc.lineAt(Math.min(at, doc.length)).from));
      view.dispatch({ effects: markOutside.of(Decoration.set(marks, true)) });
      window.clearTimeout(unmark);
      unmark = window.setTimeout(() => view.dispatch({ effects: markOutside.of(Decoration.none) }), MARK_FOR);
    };
    const stopWatching = watchPage(page, who => inTurn(() => look(who)));
    if (kept) {
      void inTurn(look); // the file may have changed since: merged, else the bar
      timer = window.setTimeout(() => void write(), SAVE_AFTER);
    }
    // a shared document's page: bound to its text, the others' cursors shown
    if (page.startsWith("/"))
      void openSharedPage(page).then(sp => {
        if (!sp) return;
        if (closed) return sp.close();
        shared = sp;
        if (kept) keepUnsaved(page, null);
        onChanged(false);
        stopWatching(); // the Mac's documents take a change of the file in; it comes here as an update
        view.dispatch({ effects: undoHistory.reconfigure([]) });
        const full = sp.text.toString();
        const parts = split(full);
        headLen = parts.head.length;
        show(oneChange(view.state.doc.toString(), parts.body)); // the document may be ahead of the file
        if (parts.head !== head) {
          head = headRead = parts.head;
          pageTextIs(page, full);
        }
        sp.text.observe(e => {
          if (e.transaction.origin === LOCAL) return;
          headLen = headAfter(e.changes.delta as { retain?: number; insert?: unknown; delete?: number }[], headLen);
          const now = sp.text.toString();
          show(oneChange(view.state.doc.toString(), now.slice(headLen)));
          if (now.slice(0, headLen) !== head) {
            head = headRead = now.slice(0, headLen);
            pageTextIs(page, now);
          }
        });
        hooks.current?.onEdited(); // anchors on the document can be found now
        sp.peers(peers => {
          onPeers?.(peers);
          const end = view.state.doc.length;
          const marks = peers.flatMap(p => {
            const [anchor, at] = [p.anchor - headLen, p.head - headLen];
            if (at < 0 || at > end) return [];
            const out: Range<Decoration>[] = [
              Decoration.widget({ widget: new PeerCaret(p.name, p.color), side: 1 }).range(at),
            ];
            const [from, to] = [Math.max(0, Math.min(anchor, at)), Math.min(end, Math.max(anchor, at))];
            if (to > from)
              out.push(Decoration.mark({ attributes: { style: `background-color: ${p.color}33` } }).range(from, to));
            return out;
          });
          view.dispatch({ effects: setPeers.of(Decoration.set(marks, true)) });
        });
      });
    return () => {
      closed = true;
      stopDrops();
      stopHeadings();
      drop.destroy();
      hooks.current?.onApi(null);
      shared?.close();
      onPeers?.([]);
      stopWatching();
      window.clearTimeout(unmark);
      onReady(null);
      // leaving the page saves what was typed; until that went through it is kept, and when it does not, for the next
      // time the page opens
      const keep = () => {
        if (shared) return;
        const left = !dropped && unsaved();
        if (left || unsavedOf(page))
          keepUnsaved(page, left ? { head, body: view.state.doc.toString(), headRead, saved, base } : null);
      };
      keep();
      void write().then(() => {
        if (shared || dropped) return;
        keep();
        pageClosed(page, !unsaved());
      });
      view.destroy();
    };
  }, [first, label, words, by, format]);
  return <div ref={host} className="page-editor" />;
}

import type { MouseEvent } from "react";
import { chatAgent } from "../../../application/agents/agents";
import { sidebarSearched } from "../../../application/conversations/search";
import { label } from "../../../application/conversations/selectors";
import { useConversationsStore } from "../../../application/conversations/store";
import { openArchive, select } from "../../../application/navigation/navigation";
import { useNavigationStore } from "../../../application/navigation/store";
import { projectName } from "../../../application/workspace/vault";
import { agent } from "../../../shared/plugins";
import { Excerpt } from "../../components/Excerpt";
import { useDerived } from "../../hooks/useDerived";
import { useSaid } from "../../hooks/useSaid";
import { useT } from "../../hooks/useT";
import { SidebarRow } from "./SidebarRow";

// the row is narrow: only the end of what comes before the words, so the words themselves are in sight
const LEAD = 14;
const near = (before: string) => (before.length > LEAD ? `…${before.slice(-LEAD).replace(/^\S*\s+/, "")}` : before);

/** Under the sidebar's sections while something is searched: the open conversations in which it was said, with the line,
 *  under how many there are in the archive. Nothing when it was said nowhere. */
export function FoundChats({ find, onMenu }: { find: string; onMenu: (key: string) => (e: MouseEvent) => void }) {
  const { t, tn } = useT();
  const chats = useConversationsStore(state => state.chats);
  const selected = useNavigationStore(state => state.selected);
  const { hits, searching } = useSaid(find, useDerived(sidebarSearched));
  const known = hits.filter(hit => chats[hit.key]);
  const open = known.filter(hit => !chats[hit.key].closed);
  const archived = known.length - open.length;
  if (!known.length && !searching) return null;
  return (
    <div className="mt-3" data-found>
      <h3 className="h-7 px-2 flex items-center text-[11px] font-semibold uppercase tracking-wider text-tertiary">
        {t("nav.said")}
      </h3>
      {archived ? (
        <SidebarRow
          kind="fold"
          name={tn("nav.saidArchived", archived)}
          onClick={() => void openArchive(undefined, find)}
        />
      ) : null}
      {open.map(({ key, ...line }) => (
        <SidebarRow
          key={key}
          kind="conv"
          data-found-key={key}
          icon="chat"
          svg={agent(chatAgent(key))?.glyph}
          name={label(key)}
          title={projectName(chats[key].project ?? "")}
          sub={<Excerpt {...line} before={near(line.before)} />}
          selected={selected === key}
          onClick={() => void select(key)}
          onContextMenu={onMenu(key)}
        />
      ))}
      {searching && !known.length ? (
        <div role="status" className="px-2 py-1 text-xs text-tertiary">
          {t("nav.saidSearching")}
        </div>
      ) : null}
    </div>
  );
}

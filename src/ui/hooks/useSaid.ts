import { useEffect, useState } from "react";
import { searchChats, type ChatHit } from "../../application/conversations/search";

const MIN_QUERY = 3;
const PAUSE = 200;
const NONE: ChatHit[] = [];

/** Where `typed` was said in the conversations `keys`, looked up once typing pauses; the last answer stays until the
 *  next. `searching` while one is on its way. */
export function useSaid(typed: string, keys: string[]): { hits: ChatHit[]; searching: boolean } {
  const query = typed.trim();
  const [answer, setAnswer] = useState({ query: "", hits: NONE });
  const off = query.length < MIN_QUERY;
  useEffect(() => {
    if (off) return;
    let live = true;
    const done = (hits: ChatHit[]) => live && setAnswer({ query, hits });
    const timer = setTimeout(
      () =>
        searchChats(query, keys)
          .then(done)
          .catch(error => {
            console.error("search_chats", error);
            done(NONE);
          }),
      PAUSE,
    );
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [query, off, keys]);
  return off ? { hits: NONE, searching: false } : { hits: answer.hits, searching: answer.query !== query };
}

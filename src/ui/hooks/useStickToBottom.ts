import { useEffect, useRef, type RefObject } from "react";
import { stickAfterScroll } from "../../domain/conversations/scroll";
import { useUiRequest } from "./useUiRequest";

const always = () => true;

/** A conversation's log that stays at the bottom while it grows: followed on every resize of the content (`msgs`) and
 *  of the log itself (a toast, a taller composer), as long as the user has not scrolled up; a "scroll-bottom" request
 *  sticks it again. `enabled`: false where the log is not a conversation's. `follow`: a last check before each scroll (a stable function).
 *  Give `onScroll` to the log; `stickRef` is for callers that unstick it themselves (a jump, Back from a page). */
export function useStickToBottom(
  log: RefObject<HTMLDivElement | null>,
  msgs: RefObject<HTMLDivElement | null>,
  enabled = true,
  follow: () => boolean = always,
) {
  const stickRef = useRef(true);
  const lastTop = useRef(0);
  useEffect(() => {
    if (!enabled) return;
    const logEl = log.current!;
    const observer = new ResizeObserver(() => {
      if (stickRef.current && follow()) logEl.scrollTop = logEl.scrollHeight;
    });
    observer.observe(msgs.current!);
    observer.observe(logEl);
    return () => observer.disconnect();
  }, [enabled, follow, log, msgs]);
  const onScroll = () => {
    const el = log.current!;
    stickRef.current = stickAfterScroll(
      stickRef.current,
      { top: el.scrollTop, height: el.scrollHeight, client: el.clientHeight },
      lastTop.current,
    );
    lastTop.current = el.scrollTop;
  };
  useUiRequest("scroll-bottom", () => {
    stickRef.current = true;
    requestAnimationFrame(() => log.current && (log.current.scrollTop = log.current.scrollHeight));
  });
  return { stickRef, onScroll };
}

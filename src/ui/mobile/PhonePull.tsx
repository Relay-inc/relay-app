import { useEffect, useRef, useState, type ReactNode } from "react";
import { refresh } from "../../application/mobile/phone";
import { refreshToday } from "../../application/mobile/today";
import { refreshWork } from "../../application/mobile/work";
import { Icon } from "../components/Icon";
import { useT } from "../hooks/useT";

const PULLED = 56; // let go past this and it refreshes
const OPEN = 48; // how far it stays open while it does
const SHOWN_MS = 400; // a refresh over the local network is done before one could see it

/** The scrolling body of the phone's lists: pulled down from its top it asks the machine for everything again. The lists
 *  also do so by themselves every few seconds; this is for who does not want to wait, or to see that it was done. */
export function PullToRefresh({ children }: { children: ReactNode }) {
  const { t } = useT();
  const gap = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const el = body.current;
    const space = gap.current;
    if (!el || !space) return;
    let from: { x: number; y: number } | null = null;
    let height = 0;
    let running = false;
    // under the finger it follows at once, let go it moves to where it stays
    const open = (to: number, moving: boolean) => {
      height = to;
      space.style.transitionDuration = moving ? "0ms" : "";
      space.style.height = `${to}px`;
      space.toggleAttribute("data-ready", to >= PULLED);
    };
    const start = (e: TouchEvent) => {
      const [touch] = e.touches;
      from = !running && e.touches.length === 1 && el.scrollTop <= 0 ? { x: touch.clientX, y: touch.clientY } : null;
    };
    const move = (e: TouchEvent) => {
      if (!from) return;
      const dy = e.touches[0].clientY - from.y;
      if (!height) {
        // up is a scroll, sideways is a row's own
        if (dy <= 0 || Math.abs(e.touches[0].clientX - from.x) >= dy) {
          from = null;
          return;
        }
        // as a scroll does: the row under the finger is not held or tapped
        e.target?.dispatchEvent(new PointerEvent("pointercancel", { bubbles: true }));
      }
      e.preventDefault();
      open(Math.max(1, Math.min(dy / 2, 80)), true);
    };
    const end = async (e: TouchEvent) => {
      if (!from) return;
      from = null;
      if (!height) return;
      if (e.type === "touchcancel" || height < PULLED) return open(0, false);
      running = true;
      setBusy(true);
      open(OPEN, false);
      await Promise.all([refresh(), refreshWork(), refreshToday(), new Promise(done => setTimeout(done, SHOWN_MS))]);
      running = false;
      setBusy(false);
      open(0, false);
    };
    el.addEventListener("touchstart", start, { passive: true });
    el.addEventListener("touchmove", move, { passive: false });
    el.addEventListener("touchend", end);
    el.addEventListener("touchcancel", end);
    return () => {
      el.removeEventListener("touchstart", start);
      el.removeEventListener("touchmove", move);
      el.removeEventListener("touchend", end);
      el.removeEventListener("touchcancel", end);
    };
  }, []);

  return (
    <>
      <div
        ref={gap}
        role="status"
        className="group flex h-0 flex-none items-center justify-center overflow-hidden text-secondary transition-[height] duration-150 ease-out"
      >
        {busy ? (
          <>
            <span className="spinner size-5" />
            <span className="sr-only">{t("phone.refreshing")}</span>
          </>
        ) : (
          <Icon name="bottom" className="glyph size-5 transition-transform group-data-ready:rotate-180" />
        )}
      </div>
      <div
        ref={body}
        className="flex min-h-0 flex-1 flex-col gap-4.5 overflow-y-auto overscroll-y-contain px-4 pt-1 pb-32"
      >
        {children}
      </div>
    </>
  );
}

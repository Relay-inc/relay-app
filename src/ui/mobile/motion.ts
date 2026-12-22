import { flushSync } from "react-dom";
import { still } from "../../application/motion";

// What moves on the phone when something goes or changes size. What appears moves in css (ui/styles/phone-motion.css).
const EASE = { duration: 220, easing: "ease-out" };

/** A row that goes: it slides off to a side, then the list closes over it. Resolves when it is gone from view, to take
 *  it off the list then; at once when nothing moves. */
export async function leave(row: Element | null | undefined, way: "left" | "right") {
  if (!(row instanceof HTMLElement) || still()) return;
  const off = { transform: `translateX(${way === "right" ? 100 : -100}%)` };
  row.style.overflow = "hidden";
  row.style.pointerEvents = "none"; // not swiped again on its way out
  await row.lastElementChild?.animate([{}, off], { ...EASE, duration: 160, fill: "forwards" }).finished.catch(() => {});
  await row
    .animate([{ height: `${row.offsetHeight}px` }, { height: "0px" }], { ...EASE, duration: 160, fill: "forwards" })
    .finished.catch(() => {});
}

/** A row that came back: the list opens for it. */
export function enter(row: Element | null) {
  if (!(row instanceof HTMLElement) || still()) return;
  row.animate([{ height: "0px", opacity: 0 }, { height: `${row.offsetHeight}px` }], EASE);
}

/** A box that a change makes taller or shorter goes there smoothly. */
export function resize(box: HTMLElement | null, change: () => void) {
  const from = box?.offsetHeight;
  flushSync(change);
  if (!box || box.offsetHeight === from || still()) return;
  box.animate(
    [
      { height: `${from}px`, overflow: "hidden" },
      { height: `${box.offsetHeight}px`, overflow: "hidden" },
    ],
    EASE,
  );
}

/** A sheet that closes slides down from where it is, however it was closed: a copy does, the sheet itself is gone.
 *  `dim` is the dark layer, the sheet its only child. */
export function sink(dim: HTMLElement) {
  if (still()) return;
  const copy = dim.cloneNode(true) as HTMLElement;
  const sheet = copy.firstElementChild as HTMLElement;
  copy.inert = true;
  copy.ariaHidden = "true";
  // the page's own text style, which the sheet took from the app around it; and no second rise
  copy.classList.add("text-base", "text-label", "pointer-events-none");
  copy.style.animation = sheet.style.animation = "none";
  document.body.append(copy);
  sheet.scrollTop = dim.firstElementChild?.scrollTop ?? 0;
  copy.animate([{}, { backgroundColor: "transparent" }], EASE);
  sheet
    .animate([{}, { transform: "translateY(100%)" }], EASE)
    .finished.catch(() => {})
    .finally(() => copy.remove());
}

// let go this far down (px), or this fast (px/ms), the sheet closes
const FAR = 96;
const FAST = 0.5;
/** A sheet dragged down with a finger follows it, and closes when let go far or fast enough. Only from the top of what
 *  it scrolls: anywhere else a drag scrolls. Returns what takes the listeners off again. */
export function dragDown(sheet: HTMLElement, close: () => void) {
  let from: { y: number; at: number } | null = null;
  let dy = 0;
  const start = (e: TouchEvent) => {
    dy = 0;
    from = null;
    if (e.touches.length > 1) return;
    for (let el = e.target as Element | null; el; el = el === sheet ? null : el.parentElement)
      if (el.scrollTop > 0) return;
    from = { y: e.touches[0].clientY, at: e.timeStamp };
  };
  const move = (e: TouchEvent) => {
    if (!from) return;
    const d = e.touches[0].clientY - from.y;
    // up first: this touch scrolls
    if (!dy && d <= 0) {
      from = null;
      return;
    }
    // before the web view takes the touch for a scroll
    if (e.cancelable) e.preventDefault();
    dy = Math.max(0, d);
    sheet.style.transform = `translateY(${dy}px)`;
  };
  const end = (e: TouchEvent) => {
    if (!from || !dy) return;
    const fast = dy > 24 && dy / (e.timeStamp - from.at) > FAST;
    from = null;
    if (e.type === "touchend" && (dy > FAR || fast)) return close();
    sheet.style.transform = "";
    if (!still()) sheet.animate([{ transform: `translateY(${dy}px)` }, {}], EASE);
  };
  sheet.addEventListener("touchstart", start, { passive: true });
  sheet.addEventListener("touchmove", move, { passive: false });
  sheet.addEventListener("touchend", end);
  sheet.addEventListener("touchcancel", end);
  return () => {
    sheet.removeEventListener("touchstart", start);
    sheet.removeEventListener("touchmove", move);
    sheet.removeEventListener("touchend", end);
    sheet.removeEventListener("touchcancel", end);
  };
}

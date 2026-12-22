/** Nothing moves: Reduce motion, or Settings › General › Small animations off. */
export const still = () =>
  document.documentElement.dataset.motion === "off" || matchMedia("(prefers-reduced-motion: reduce)").matches;

/** A change of screen on the phone as a slide (ui/styles/phone-motion.css): `in` a screen comes over from the right,
 *  `back` it leaves to the right. `change` runs a frame later, once the screen that goes is captured, so nothing may
 *  count on it right after this call. */
export function slide(way: "in" | "back", change: () => void) {
  if (still() || !document.startViewTransition) return change();
  const { dataset } = document.documentElement;
  dataset.slide = way;
  const moving = document.startViewTransition(() => {
    change();
    // the stores' changes are drawn in a microtask: the new screen is captured after it
    return new Promise<void>(resolve => setTimeout(resolve));
  });
  latest = moving;
  // skipped (another slide started, the app went to the background): the change itself was made
  moving.ready.catch(() => {});
  moving.finished
    .catch(() => {})
    .finally(() => {
      if (latest === moving) delete dataset.slide;
    });
}
let latest: ViewTransition | undefined;

/** A tick you feel: a swipe that is far enough, an answer that went through. Android only, an iPhone's web view has none. */
export function buzz() {
  if ("vibrate" in navigator) navigator.vibrate(12);
}

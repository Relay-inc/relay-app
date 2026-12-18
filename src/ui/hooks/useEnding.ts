import { useState } from "react";

/** How long after it happened something still counts as just now when it first shows (ms). */
const FRESH_MS = 4000;

/** Whether what shows happened just now (`at`, ms), so its ending may play (ui/styles/delight.css). History drawn
 *  again, or a view opened later, stays still: it is decided once, when it first shows. */
export function useFresh(at: number | undefined): boolean {
  const [fresh] = useState(() => at !== undefined && Date.now() - at < FRESH_MS);
  return fresh;
}

/** True once `on` turns true while this is mounted, not when it was true already when it first showed: a list
 *  that was just cleared, not one that was empty when you opened it. */
export function useJustTurned(on: boolean): boolean {
  const [was, setWas] = useState(on);
  const [just, setJust] = useState(false);
  if (on !== was) {
    setWas(on);
    setJust(on);
  }
  return just;
}

import { useEffect, useEffectEvent, useRef, useState } from "react";

const FOCUSABLE =
  "a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [contenteditable='true'], [tabindex]:not([tabindex='-1'])";

const MODAL = "[aria-modal='true']";

/** Whether a dialog (an element with `aria-modal`) is over the window: its keys are not the app's behind it. */
export const dialogOpen = () => !!document.querySelector(MODAL);

/** What makes a card a dialog: the props for its element (with `tabIndex` so it can hold the focus) and its keys. It
 *  takes the focus when it opens, unless a field in it did, keeps Tab inside and gives the focus back when it goes.
 *  `close`: what Escape does, left out when the app's own Escape closes it (App.tsx). */
export function useDialog<T extends HTMLElement>(label: string, close?: () => void) {
  const ref = useRef<T>(null);
  // read while it draws: a field with autoFocus has the focus by the time the effect runs
  const [before] = useState(() => document.activeElement);
  const onKey = useEffectEvent((e: KeyboardEvent) => {
    const box = ref.current;
    // a menu or a field in the dialog took the key, or a second dialog is open over this one
    if (!box || e.defaultPrevented || e.isComposing || [...document.querySelectorAll(MODAL)].pop() !== box) return;
    if (e.key === "Escape" && close) {
      e.preventDefault();
      close();
      return;
    }
    if (e.key !== "Tab" || e.metaKey || e.ctrlKey || e.altKey) return;
    // moved by hand: WebKit's own Tab skips buttons and leaves the dialog
    const stops = [...box.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
      el => el.getClientRects().length && !el.closest("[inert]"),
    );
    if (!stops.length) return;
    e.preventDefault();
    const at = stops.indexOf(document.activeElement as HTMLElement);
    const to = e.shiftKey ? (at <= 0 ? stops.length - 1 : at - 1) : (at + 1) % stops.length;
    stops[to].focus();
  });
  useEffect(() => {
    const box = ref.current;
    if (box && !box.contains(document.activeElement)) box.focus({ preventScroll: true });
    const listener = (e: KeyboardEvent) => onKey(e);
    window.addEventListener("keydown", listener);
    return () => {
      window.removeEventListener("keydown", listener);
      // what closed it may have put the focus somewhere itself
      if (before instanceof HTMLElement && before.isConnected && document.activeElement === document.body)
        before.focus({ preventScroll: true });
    };
  }, [before]);
  return { ref, role: "dialog", "aria-modal": true, "aria-label": label, tabIndex: -1 } as const;
}

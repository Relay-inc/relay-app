import { useEffect } from "react";
import { useSettingsStore } from "../../application/settings/store";
import { close, initSettingsWindow, openLink } from "../../application/settings/window";
import { SettingsApp } from "../features/settings/SettingsApp";
import { modKey } from "../../shared/platform";

// the settings window's keys: Escape and Cmd-W (Ctrl-W on Windows) close it. An Escape a menu or a field took is theirs
function onKey(e: KeyboardEvent) {
  if (e.defaultPrevented) return;
  if (e.key === "Escape" || (modKey(e) && e.key === "w")) close();
}
// a web link (Google's app password page) opens in the browser, the settings window never navigates
function onLink(e: MouseEvent) {
  const link = e
    .composedPath()
    .find((node): node is HTMLAnchorElement => node instanceof HTMLAnchorElement && node.href.startsWith("https:"));
  if (!link) return;
  e.preventDefault();
  openLink(link.href);
}

/** The settings window: its keys and links, registered once; the pages once the settings are read. */
export function SettingsShell() {
  const loaded = useSettingsStore(s => s.loaded);
  useEffect(() => {
    initSettingsWindow();
    window.addEventListener("keydown", onKey);
    document.addEventListener("click", onLink);
    return () => {
      window.removeEventListener("keydown", onKey);
      document.removeEventListener("click", onLink);
    };
  }, []);
  return loaded ? <SettingsApp /> : null;
}

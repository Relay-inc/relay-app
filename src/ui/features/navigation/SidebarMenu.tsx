import { useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type KeyboardEvent, type Ref } from "react";
import { Icon } from "../../components/Icon";
import { Glyph } from "../../components/Glyph";

/** One row of the menu.
 *  - `icon` a named icon, or `mark`: a board's 24×24 glyph, drawn before the label.
 *  - `head`: a small heading, not a button. `title` with `detail`: the menu's header, naming what it acts on.
 *  - `sep`: a hairline between groups.
 *  - `danger`: an item that throws something away, in red (Delete).
 *  - `checked`: a tick before the label, for a state that is on; `disabled` greys it and picks nothing.
 *  - `hint`: quiet text on the right, a shortcut (⌘W).
 *  - `sub`: a submenu that opens beside the row on hover or click; its items are picked by their own ids. */
export type MenuItem = {
  id: string;
  label: string;
  head?: boolean;
  title?: boolean;
  detail?: string;
  sep?: boolean;
  icon?: string;
  mark?: string;
  danger?: boolean;
  checked?: boolean;
  disabled?: boolean;
  hint?: string;
  sub?: MenuItem[];
};

const MARGIN = 8;
const ITEM = "[role^='menuitem']:not(:disabled)";
const ICON = "glyph size-3.75 flex-none text-secondary group-hover:text-on-accent group-focus:text-on-accent";
const PANEL =
  "fixed z-20 min-w-45 max-h-screen overflow-y-auto grid p-1 bg-bg border border-separator rounded-lg shadow-lg";

/** Where a menu panel of this size goes near (x, y) to stay in the window: up when it opens low, left when it would
 *  pass the right edge (a submenu goes to the left of its row then: `flip` is the row's left edge). */
function fit(node: HTMLDivElement, x: number, y: number, flip?: number) {
  const { width, height } = node.getBoundingClientRect();
  const left = x + width + MARGIN > window.innerWidth && flip !== undefined ? flip - width : x;
  return {
    left: `${Math.max(MARGIN, Math.min(left, window.innerWidth - width - MARGIN))}px`,
    top: `${Math.max(MARGIN, Math.min(y, window.innerHeight - height - MARGIN))}px`,
  };
}

function Rows({
  items,
  onPick,
  onSub,
  open,
}: {
  items: MenuItem[];
  onPick: (id: string) => void;
  onSub?: (i: number | null, row: DOMRect) => void;
  open?: number | null;
}) {
  const ticks = items.some(item => item.checked !== undefined);
  return items.map((item, i) => {
    if (item.sep) return <div key={i} className="h-px my-1 mx-1 bg-separator" role="separator" />;
    if (item.title)
      return (
        <div key={i} className="max-w-2xs px-2.5 pt-1 pb-1.5">
          <div className="text-xs font-semibold text-label truncate">{item.label}</div>
          {item.detail ? <div className="text-[11px] text-secondary truncate">{item.detail}</div> : null}
        </div>
      );
    if (item.head)
      return (
        <div key={i} className="px-2.5 pt-1.5 pb-0.5 text-xs font-semibold text-secondary">
          {item.label}
        </div>
      );
    const lit = open === i; // its submenu is open
    const colour = item.danger
      ? "text-late hover:bg-late focus:bg-late"
      : lit
        ? "bg-accent text-on-accent"
        : "text-label hover:bg-accent focus:bg-accent";
    return (
      <button
        key={i}
        className={`group max-w-2xs flex items-center gap-2 px-2.5 py-1 rounded-sm text-sm text-left disabled:opacity-50 disabled:pointer-events-none ${colour} hover:text-on-accent focus:text-on-accent outline-0`}
        disabled={item.disabled}
        role={item.checked !== undefined ? "menuitemcheckbox" : "menuitem"}
        aria-checked={item.checked}
        aria-haspopup={item.sub ? "menu" : undefined}
        aria-expanded={item.sub ? lit : undefined}
        onMouseEnter={e => onSub?.(item.sub ? i : null, e.currentTarget.getBoundingClientRect())}
        onClick={e => (item.sub ? onSub?.(lit ? null : i, e.currentTarget.getBoundingClientRect()) : onPick(item.id))}
      >
        {ticks ? (
          <span className="w-3 flex-none grid place-items-center">
            {item.checked ? <Icon name="check" className="glyph size-3 stroke-[2.5]" /> : null}
          </span>
        ) : null}
        {item.mark ? (
          <Glyph svg={item.mark} viewBox="0 0 24 24" className={ICON} />
        ) : item.icon ? (
          <Icon
            name={item.icon}
            className={`${item.danger ? ICON.replace("text-secondary", "text-late") : ICON} ${lit ? "text-on-accent!" : ""}`}
          />
        ) : null}
        <span className="truncate flex-1">{item.label}</span>
        {item.hint ? (
          <span
            className={`pl-3 text-xs ${lit ? "" : "text-tertiary"} group-hover:text-on-accent group-focus:text-on-accent`}
          >
            {item.hint}
          </span>
        ) : null}
        {item.sub ? (
          <Icon
            name="right"
            className={`glyph size-3 -mr-1 ${lit ? "" : "text-tertiary"} group-hover:text-on-accent group-focus:text-on-accent`}
          />
        ) : null}
      </button>
    );
  });
}

/** The right-click menu at the pointer: buttons in groups, a header, headings, ticks, shortcuts and one level of
 *  submenus. `onPick` gets the item's id, a submenu item's too. */
export function SidebarMenu({
  x,
  y,
  items,
  onPick,
  ref,
}: {
  x: number;
  y: number;
  items: MenuItem[];
  onPick: (id: string) => void;
  ref?: Ref<HTMLDivElement>;
}) {
  const own = useRef<HTMLDivElement>(null);
  const subEl = useRef<HTMLDivElement>(null);
  useImperativeHandle(ref, () => own.current!);
  const byKey = useRef(false); // → asked for the submenu: its first item takes the focus
  const [open, setOpen] = useState<{ i: number; row: DOMRect } | null>(null);
  useLayoutEffect(() => {
    Object.assign(own.current!.style, fit(own.current!, x, y));
  }, [x, y, items.length]);
  const sub = open ? items[open.i]?.sub : undefined;
  // the submenu starts beside its row, 5px up so its first item lines up with the row
  const subX = open ? open.row.right - 2 : 0;
  const subY = open ? open.row.top - 5 : 0;
  useLayoutEffect(() => {
    if (subEl.current && open) Object.assign(subEl.current.style, fit(subEl.current, subX, subY, open.row.left));
  }, [open, subX, subY]);
  // the arrows walk the items, → opens a submenu and ← goes back to its row
  const [before] = useState(() => document.activeElement);
  useEffect(() => {
    own.current?.focus({ preventScroll: true });
    return () => {
      // back to where it was, unless what was picked took the focus
      if (before instanceof HTMLElement && before.isConnected && document.activeElement === document.body)
        before.focus({ preventScroll: true });
    };
  }, [before]);
  useEffect(() => {
    if (byKey.current) subEl.current?.querySelector<HTMLElement>(ITEM)?.focus();
    byKey.current = false;
  }, [open]);
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const at = document.activeElement;
    const inSub = !!subEl.current?.contains(at);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      const items = [...(inSub ? subEl : own).current!.querySelectorAll<HTMLElement>(ITEM)].filter(
        el => inSub || !subEl.current?.contains(el),
      );
      const i = items.indexOf(at as HTMLElement);
      const to = e.key === "ArrowDown" ? (i + 1) % items.length : i <= 0 ? items.length - 1 : i - 1;
      items[to]?.focus();
    } else if (e.key === "ArrowRight" && !inSub && at instanceof HTMLElement && at.ariaHasPopup) {
      byKey.current = true;
      if (at.ariaExpanded === "true") subEl.current?.querySelector<HTMLElement>(ITEM)?.focus();
      else at.click();
    } else if (e.key === "ArrowLeft" && inSub) {
      own.current?.querySelector<HTMLElement>("[aria-expanded='true']")?.focus();
      setOpen(null);
    } else return;
    e.preventDefault();
  };
  return (
    <div
      ref={own}
      role="menu"
      tabIndex={-1}
      onKeyDown={onKey}
      className={`${PANEL} outline-0`}
      style={{ left: x, top: y }}
    >
      <Rows
        items={items}
        onPick={onPick}
        open={open?.i ?? null}
        onSub={(i, row) => setOpen(i === null ? null : { i, row })}
      />
      {/* inside the menu's element, so a click in it is not a click outside; fixed, so the scroll box doesn't clip it */}
      {sub ? (
        <div ref={subEl} role="menu" className={PANEL} style={{ left: subX, top: subY }}>
          <Rows items={sub} onPick={onPick} />
        </div>
      ) : null}
    </div>
  );
}

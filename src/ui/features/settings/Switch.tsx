import { useEffect, useRef, useState } from "react";

/** A switch, 32×20: on is the accent, off a filled track, the thumb white. The box keeps what
 *  was clicked until `on` changes, so a slow save does not flick it back; when the promise `onToggle` gives ends, it
 *  shows `on` again, so a save that failed puts it back. The thumb stretches on its way across
 *  (ui/styles/delight.css), only once it was used: one that is on when it first shows stays still. */
export function Switch({
  id,
  on,
  label,
  disabled = false,
  onToggle,
}: {
  id: string;
  on: boolean;
  label?: string; // the accessible name when no <label> points at it
  disabled?: boolean;
  onToggle: (on: boolean) => void | Promise<unknown>;
}) {
  const ref = useRef<HTMLInputElement>(null);
  const [used, setUsed] = useState(false);
  const [ended, setEnded] = useState(0);
  useEffect(() => {
    if (ref.current) ref.current.checked = on;
  }, [on, ended]);
  return (
    <input
      ref={ref}
      type="checkbox"
      role="switch"
      id={id}
      aria-label={label}
      defaultChecked={on}
      disabled={disabled}
      onChange={e => {
        setUsed(true);
        const saving = onToggle(e.target.checked);
        if (saving) void saving.finally(() => setEnded(n => n + 1));
      }}
      data-used={used || undefined}
      className="dl-squash relative m-0 h-5 w-8 flex-none cursor-default appearance-none rounded-full bg-fill-2 transition-colors duration-150 ease-out after:absolute after:top-0.5 after:left-0.5 after:size-4 after:rounded-full after:bg-white after:shadow-[0_1px_2px_rgba(0,0,0,.25)] after:transition-transform after:duration-150 after:ease-out checked:bg-accent checked:after:translate-x-3 focus-visible:ring-3 ring-s-ring focus-visible:outline-none disabled:opacity-50"
    />
  );
}

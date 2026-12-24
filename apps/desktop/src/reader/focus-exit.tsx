import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";

/** How long the exit button stays after Focus starts or after the mouse leaves the top of the reading area. */
export const FOCUS_EXIT_IDLE_MS = 2500;
/** Hovering this strip at the top of the reading area (it contains the button) shows the button. */
const REVEAL_ZONE_PX = 80;

/**
 * Floating "exit Focus" button: shown for a moment, then out of the way while reading. It returns when the mouse reaches the top of
 * `area` and stays while the mouse is there or the button has focus. Esc works either way.
 */
export function FocusExit({ area, onExit }: { area: HTMLElement | null; onExit(): void }) {
  const [hidden, setHidden] = useState(false);
  const [focused, setFocused] = useState(false);
  const timer = useRef(0);

  useEffect(() => {
    let held = false;
    const hideLater = () => {
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setHidden(true), FOCUS_EXIT_IDLE_MS);
    };
    const onMove = (e: MouseEvent) => {
      if (!area || e.clientY > area.getBoundingClientRect().top + REVEAL_ZONE_PX) return;
      setHidden(false);
      window.clearTimeout(timer.current);
      held = true;
    };
    // leaving the strip (downwards or out of the area) restarts the countdown
    const onAway = (e: MouseEvent) => {
      if (!held || (e.type === "mousemove" && area && e.clientY <= area.getBoundingClientRect().top + REVEAL_ZONE_PX)) return;
      held = false;
      hideLater();
    };
    hideLater();
    area?.addEventListener("mousemove", onMove);
    area?.addEventListener("mousemove", onAway);
    area?.addEventListener("mouseleave", onAway);
    return () => {
      area?.removeEventListener("mousemove", onMove);
      area?.removeEventListener("mousemove", onAway);
      area?.removeEventListener("mouseleave", onAway);
      window.clearTimeout(timer.current);
    };
  }, [area]);

  return (
    // centring lives on the wrapper: the button's own hover and reduced-motion `translate` rules would override it
    // biome-ignore lint/a11y/noStaticElementInteractions: it only watches the focus of the button inside
    <div
      data-focus-exit
      data-hidden={hidden && !focused}
      onFocus={() => setFocused(true)}
      onBlur={() => setFocused(false)}
      className="pt-ui absolute inset-x-0 top-3 z-30 mx-auto w-fit rounded-xl bg-popover p-1 text-popover-foreground shadow-lg ring-1 ring-foreground/10 transition-[translate,opacity] duration-200 ease-out data-[hidden=true]:pointer-events-none data-[hidden=true]:-translate-y-[calc(100%+0.75rem)] data-[hidden=true]:opacity-0 motion-reduce:transition-none"
    >
      <Button variant="ghost" size="sm" onClick={onExit}>
        Thoát chế độ tập trung <Kbd>Esc</Kbd>
      </Button>
    </div>
  );
}

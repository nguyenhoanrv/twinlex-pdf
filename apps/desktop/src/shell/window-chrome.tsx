// macOS draws the app up to the top edge of the window (titleBarStyle Overlay): the three window buttons sit on the app's own bars, which
// must leave room for them and let the window be dragged. Windows and Linux keep the system title bar, so none of this applies there.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { cn } from "cn";
import { useEffect, useState } from "react";
import { IS_MAC } from "@/lib/platform";

/** True while the window buttons overlap the app: macOS and not full screen. */
export function useWindowButtons(mac = IS_MAC): boolean {
  const [fullscreen, setFullscreen] = useState(false);
  useEffect(() => {
    if (!mac) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    try {
      const win = getCurrentWindow();
      const read = () =>
        void win
          .isFullscreen()
          .then((on) => !disposed && setFullscreen(!!on))
          .catch(() => {});
      read();
      win
        .onResized(read)
        .then((fn) => (disposed ? fn() : (unlisten = fn)))
        .catch(() => {});
    } catch {
      // no Tauri window (tests)
    }
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [mac]);
  return mac && !fullscreen;
}

/** An empty strip that drags the window, as tall as the window buttons need. */
export function DragStrip({ className }: { className?: string }) {
  return <div data-tauri-drag-region aria-hidden="true" className={cn("h-6 w-full flex-none", className)} />;
}

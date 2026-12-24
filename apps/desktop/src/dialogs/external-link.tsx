import { openUrl } from "@tauri-apps/plugin-opener";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";

/** A link in running text that opens in the user's browser. */
export function ExternalLink({ url, children }: { url: string; children: ReactNode }) {
  return (
    <Button
      type="button"
      variant="link"
      size="sm"
      className="h-auto p-0 text-xs whitespace-normal"
      onClick={() => openUrl(url).catch((error) => console.warn("Không mở được trình duyệt:", error))}
    >
      {children}
    </Button>
  );
}
